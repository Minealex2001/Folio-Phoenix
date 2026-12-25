// The small pages around a published one (pages.rs). What goes after the `#` opens a private page: it stays in the
// links between these pages, and is sent only if who reports a problem ticks the box.
"use strict";

const at = document.body.dataset.at;
const $ = (id) => document.getElementById(id);
const whole = location.origin + at + location.hash;

$("back").href = at + location.hash;
$("web").href = "https://app.folio.com.es/#copy=" + encodeURIComponent(whole);

const copy = $("copy");
const label = copy.textContent;
let back;
copy.addEventListener("click", async () => {
  try {
    await navigator.clipboard.writeText(whole);
  } catch {
    // Without https the browser keeps the clipboard to itself.
    const field = document.createElement("textarea");
    field.value = whole;
    document.body.append(field);
    field.select();
    const done = document.execCommand("copy");
    field.remove();
    if (!done) return;
  }
  copy.textContent = copy.dataset.done;
  clearTimeout(back);
  back = setTimeout(() => { copy.textContent = label; }, 2500);
});

const what = $("what");
const send = $("send");
what.addEventListener("input", () => { send.disabled = !what.value.trim(); });
send.addEventListener("click", async () => {
  send.disabled = true;
  $("failed").hidden = true;
  let status = 0;
  try {
    const link = $("whole").checked ? whole : null;
    status = (await fetch(at + "/report", { method: "POST", body: JSON.stringify({ text: what.value, link }) })).status;
  } catch { /* no connection */ }
  if (status === 200) {
    document.body.dataset.view = "thanks";
    return;
  }
  $("failed").textContent = status === 429 ? $("failed").dataset.many : $("failed").dataset.other;
  $("failed").hidden = false;
  send.disabled = false;
});
