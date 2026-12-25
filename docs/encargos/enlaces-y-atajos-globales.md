# Encargo: Enlaces folio:// y atajos globales del sistema

Rama: `cloud/enlaces-y-atajos-globales`. Este PR está abierto para que un agente lo recoja: el encargo completo está aquí y en `docs/encargos/enlaces-y-atajos-globales.md`. No se fusiona solo; lo revisa el dueño.

Cada subida de código a esta rama pasa los tests en Windows, macOS y Linux (CI) y genera los tres instaladores como artefactos de la compilación «Release», sin publicarlos.

## Contexto y reglas

Folio is a Notion-like desktop app in Rust + GPUI 0.3.0 for Windows, macOS and Linux (this repository,
public, proprietary licence, default branch master). Read CLAUDE.md at the root first: it is the project's
memory and its rules are binding (the owner writes Spanish and the UI is Spanish; no shells: a feature
counts only when it works end to end; everything must exist on the three systems, and what cannot be run
is labelled «solo compila» / «probado en CI» / «sin hacer»; portable Rust, OS-specific code only behind
#[cfg] modules with their own interface; no secrets or personal data in commits or logs; animations and
«Reducir movimiento» are requirements; subagents never above opus). Before designing anything, read how
the old Flutter app did it (docs/referencia/, and the read-only repository Minealex2001/Folio) and say
where you differ. You run on Linux: compile (system packages are listed in .github/workflows/ci.yml), run
the tests, and open the app under Xvfb with a temporary --data-dir (tools/ci/smoke.sh shows how); you
cannot open it on Windows or macOS, so say plainly what nobody has seen working. Read official
documentation instead of trusting memory, and cite it. Work on the branch of this pull request (CI already
runs on cloud/** on the three systems: get it green), push to it, keep the pull request open and do not
merge it; never force-push, never push to master. If dependencies change, regenerate the third-party
notices (docs/LICENCIAS.md). Other agents work at the same time on the other cloud/ branches listed in
the open pull requests: keep edits to shared files (main.rs, app.rs, settings_view.rs, ci.yml, CLAUDE.md,
docs/PLAN_MIGRACION.md) small and additive. When you finish, update CLAUDE.md and docs/PLAN_MIGRACION.md
with what was delivered and what stays unverified, and rewrite the PR description in Spanish: what works
and how each part was verified, what is «solo compila», what the owner must do by hand, what you left out
and why, new dependencies and licences, links to the green runs.

## Qué hay que hacer

Two system functions of the old app that the new one lacks (docs/referencia/busqueda-navegacion-estructura.md
and formato-y-atajos.md; the plan's inventory lists «Enlaces profundos folio://» and «Atajos globales del
sistema»): links that open Folio on a page from outside, and shortcuts that work when Folio is not in
front. CLAUDE.md notes that GPUI 0.3.0 has no global shortcuts and that Reuniones and quick capture miss
them. Both are OS work behind an interface, a module per system, like instance.rs and file_assoc.rs.
1. folio:// links: decide the address format with the old app's in view (page, block, notebook; never a
   title or any text of a note in the address), register the scheme per user on Windows (registry),
   macOS (Info.plist in tools/macos/bundle.sh plus the open-URL event) and Linux (.desktop
   x-scheme-handler, also from the AppImage), separately for Nightly (its own scheme or its own
   registration, by build identity). A link reaches the running instance through the existing
   single-instance channel, or starts Folio; a locked or closed notebook asks to unlock and then goes to
   the page; an unknown or trashed target says so. «Copiar enlace» on pages and blocks produces them, and
   pasting one inside Folio becomes a normal internal link.
2. Treat every incoming link as hostile: it can only navigate. No action, no setting, no file path, no
   import is ever triggered by a link; length and character limits; tests with malformed and malicious
   addresses.
3. Global shortcuts: Windows RegisterHotKey; macOS Carbon RegisterEventHotKey (no accessibility
   permission needed; cite the source); Linux X11 key grabs, and on Wayland the GlobalShortcuts desktop
   portal where the compositor has it, with an honest message where it does not. Conflicts with another
   program are detected and shown, never silent.
4. What they do, configurable in Ajustes with a recorder control for the keys (animated, per-system key
   names through wording.rs): show/hide Folio, quick capture of a task (capture.rs, today Ctrl+Shift+T
   only inside the app), global search, start/stop a meeting recording. Defaults: propose them in the PR
   after checking the old app's and the usual system shortcuts on the three systems; off where a safe
   default does not exist.
5. They work with the window hidden in the tray / menu bar and do not steal focus when the action does
   not need a window.
6. Tests: address parsing and the single-instance hand-over on the three systems in CI; on Linux under
   Xvfb, end to end: xdg-open of a folio:// address opens the page in the running instance, and a key
   pressed with the window hidden triggers the capture (screenshots). Windows and macOS registration:
   what CI can check (the registry entry, the plist, a second launch with the address as argument) and
   the rest «solo compila», with the owner's manual steps.
