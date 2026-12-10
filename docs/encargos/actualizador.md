# Encargo: Actualizador con canales y firma propia

Rama: `cloud/actualizador`. Este PR está abierto para que un agente lo recoja: el encargo completo está aquí y en `docs/encargos/actualizador.md`. No se fusiona solo; lo revisa el dueño.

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

Build Folio's updater end to end. Decisions are in CLAUDE.md, section «Distribución».
1. A crate without UI (crates/update): a signed release index per channel (version, date, notes, per-platform
   asset with URL, size, SHA-256); Ed25519 verification with the public key embedded; version comparison
   with channel rules (moving to a lower channel never downgrades); download with resume, size and hash
   check, HTTPS only, redirects limited to the expected hosts; a state machine that survives a restart.
   Nothing unverified is ever executed.
2. Applying it: Windows runs the verified Inno Setup installer silently for the user and restarts; macOS
   replaces Folio.app atomically and relaunches; Linux replaces the AppImage atomically. Never during a
   meeting, a backup or an import.
3. Before a version with a newer notebook format: automatic backup of every notebook with the existing
   engine (crates/store/src/backup.rs); refuse to continue if it fails.
4. Signing: a small Rust tool in tools/ that creates a key pair, signs and verifies the index; the release
   workflow signs with a private key from a GitHub Actions secret. Do not generate or commit a private key:
   commit only a TEST public key for tests, leave the real one as a constant the owner fills in, and have
   the app refuse to update while it is the placeholder.
5. In the app: Ajustes › «Actualizaciones» (channel with a plain warning for Nightly, check now, automatic
   check, version, notes, progress, «Reiniciar para actualizar», last error) and a discreet status-bar
   indicator. folio-ui components and tokens, animated, Spanish.
6. Nightly side by side: a build-time channel identity (name «Folio Nightly», bundle id, data folder,
   single-instance key, autostart entry, file-association id) so Nightly never touches Stable/Beta data.
Tests: valid/invalid/wrong-key/truncated signature, tampered hash, downgrade refused, channel rules, resume
after a cut download (local HTTP server), wrong size, redirect to another host, state after restart, the
backup gate.
