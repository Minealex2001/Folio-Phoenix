# Encargo: macOS y Linux: cerrar lo que quedó sin hacer

Rama: `cloud/plataformas`. Este PR está abierto para que un agente lo recoja: el encargo completo está aquí y en `docs/encargos/plataformas.md`. No se fusiona solo; lo revisa el dueño.

Cada subida de código a esta rama pasa los tests en Windows, macOS y Linux (CI) y genera los tres instaladores como artefactos de la compilación «Release», sin publicarlos.

## Contexto y reglas

Folio is a Notion-like desktop app in Rust + GPUI 0.3.0 for Windows, macOS and Linux (this repository,
public, proprietary licence, default branch master). Read CLAUDE.md at the root first: it is the project's
memory and its rules are binding (the owner writes Spanish and the UI is Spanish; no shells: a feature
counts only when it works end to end; everything must exist on the three systems, and what cannot be run
is labelled «solo compila» / «probado en CI» / «sin hacer»; portable Rust, OS-specific code only behind
#[cfg] modules with their own interface; no secrets or personal data in commits or logs). You run on Linux
with no display: compile (system packages are listed in .github/workflows/ci.yml) and run tests; you cannot
open the app on Windows or macOS, so say plainly what nobody has seen working. Read official documentation
instead of trusting memory, and cite it. Work on the branch named below, add cloud/** to ci.yml's triggers
on your branch and get CI green on the three systems, open a pull request against master and do not merge
it; never force-push, never push to master. If dependencies change, regenerate the third-party notices
(docs/LICENCIAS.md). Two other agents work tonight on the other cloud/ branches: keep edits to shared files
small. The PR description, in Spanish: what works and how each part was verified, what is «solo compila»,
what the owner must do by hand, what you left out and why, new dependencies and licences, links to the
green runs.

## Qué hay que hacer

Close what is «sin hacer» on macOS and Linux, listed in CLAUDE.md and docs/INSTALAR_EN_MAC.md, in the OS
modules of crates/app/src (tray.rs, shell.rs, instance.rs, autostart.rs, file_assoc.rs, paths.rs) and
crates/meeting. Do not touch the release workflow or the updater.
1. Minimise to the tray / menu bar outside Windows; really hide the window on Linux instead of minimising.
2. Per-system wording everywhere the UI says «bandeja», «Windows», «Explorador» or a Ctrl shortcut: one
   helper, used by every text; a test that fails if a UI string hard-codes one of those.
3. The meeting worker's GPU list on macOS (Metal) so «automático» does not fall back to the small model.
4. File association on macOS and Linux working through the existing queue (a .foliobackup opened from
   Finder or the file manager reaches the restore dialog), with tests of the message path.
5. round_corners for the floating meeting window outside Windows, or a note of why the system already
   does it.
6. Third-party notices: the 39 crates without their own licence file get their copyright line from their
   repositories (clarify entries in about.toml or files in licenses/texts), each checked against the source.
7. Extend the CI smoke tests on macOS and Linux beyond «it starts»: second launch finds the first, the
   autostart entry is written and removed, a .foliobackup passed on the command line reaches the queue.
Label every item in the PR as «probado en CI» (say what ran) or «solo compila».
