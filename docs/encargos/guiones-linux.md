# Encargo: Guiones de prueba de interfaz en Linux y dos fallos vistos

Rama: `cloud/guiones-linux`. Este PR está abierto para que un agente lo recoja: el encargo completo está aquí y en `docs/encargos/guiones-linux.md`. No se fusiona solo; lo revisa el dueño.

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

The UI test scripts in tools/ui-test are PowerShell and Windows-only (CLAUDE.md lists this as «sin hacer»
outside Windows), so cloud agents cannot «use each control in the app» as the owner demands. Build the
Linux equivalent and prove it by fixing two known bugs with it. Do not touch the release workflow.
1. A small Rust tool in tools/ (for example tools/folio-drive, outside the app binary) that launches Folio
   itself, finds the window only by the PID it launched (_NET_WM_PID plus the process path; never by title
   or process name) and accepts the same verb language as kdrive.ps1 and drive4.ps1: click, hold, rhold,
   drag, scroll, key, text, enter, esc, wait, snap:name (PNG), size, min, restore, and the second-window
   verbs (snappop, pophold, inactive/active). Read both scripts first and keep the syntax identical so one
   script file runs on both systems where the verbs allow it.
2. On Linux it may do what Windows cannot: modifier keys (Ctrl/Alt/Shift chords), since it runs on a
   private Xvfb display. It must refuse to run on a display it did not start unless a flag says so, never
   touch the user's clipboard, and kill only its own PIDs.
3. Screenshots straight from the X server (x11rb, already a dependency of the app on Linux), no external
   programs required beyond Xvfb.
4. A CI job on Linux that runs a short script against a temporary notebook (FOLIO_AUTO_NOTEBOOK=1): open a
   page, type, open Ajustes, switch views with FOLIO_START_VIEW, and upload the PNGs as run artifacts; the
   job fails if a snapshot is blank or the app died.
5. macOS: investigate what a runner allows (CGEvent to a PID, screencapture) and either implement the same
   verbs or document precisely why not; label it honestly.
6. Use the tool to reproduce, fix and show before/after for the two bugs in CLAUDE.md: a board inside a
   page cuts the last card of a column with three or more cards; the calendar week view opens scrolled to
   01:00 instead of around the current hour (check what the old app did).
7. With the modifier keys now available, run the shortcuts the owner could never have automated (Alt+arrows,
   Ctrl+Z on the board, Ctrl+click on links, Ctrl+Shift+T, Ctrl+Shift+B) and report each as works / broken
   on Linux; fix what is broken if it is small, list it otherwise.
8. Document the tool in tools/README.md and the «Probar en la app» section of CLAUDE.md.
