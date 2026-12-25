// The page of an invitation's link (invited.rs). What goes after the `#` opens the invitation: it is only copied,
// never sent.
"use strict";

const button = document.getElementById("copy");
const label = button.textContent;
let back;

// (an invitation to a team)
if (location.hash.startsWith("#t.")) {
  for (const e of document.querySelectorAll("[data-team]")) e.textContent = e.dataset.team;
}

if (!/^#(t\.)?[^.]+\.[^.]+$/.test(location.hash)) document.body.dataset.view = "expired";

button.addEventListener("click", async () => {
  try {
    await navigator.clipboard.writeText(location.href);
  } catch {
    // A server at home without a certificate of its own: the browser keeps the clipboard to itself there.
    const field = document.createElement("textarea");
    field.value = location.href;
    document.body.append(field);
    field.select();
    const done = document.execCommand("copy");
    field.remove();
    if (!done) return;
  }
  button.textContent = button.dataset.done;
  clearTimeout(back);
  back = setTimeout(() => { button.textContent = label; }, 2500);
});
