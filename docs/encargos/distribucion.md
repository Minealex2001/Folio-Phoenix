# Encargo: Distribución: instaladores completos y verificados

Rama: `cloud/distribucion`. Este PR está abierto para que un agente lo recoja: el encargo completo está aquí y en `docs/encargos/distribucion.md`. No se fusiona solo; lo revisa el dueño.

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

Finish the release pipeline in .github/workflows/release.yml, tools/windows/folio.iss, tools/macos/ and
tools/linux/. Do not touch the updater (another agent's work on cloud/actualizador).
1. The meeting worker (crates/meeting-worker: whisper.cpp with Vulkan, sherpa-onnx) built on the Windows
   runner and shipped in the Windows installer with its DLLs; today the installer has no worker. On macOS
   and Linux confirm the worker is inside the dmg and the AppImage and answers --status in the workflow.
2. Each installer verified in the workflow, not only built: silent install on the Windows runner, the app
   starts and is still alive after 20 s, uninstall leaves nothing behind; the dmg mounts and the app inside
   starts; the AppImage starts under xvfb. Copy LICENSE and THIRD-PARTY-NOTICES.md into each.
3. App icon plumbing: one source image in the repo (a placeholder derived from the leaf glyph is fine, clearly
   marked provisional) converted in the build to .ico, .icns and PNG sizes, used by the exe, the installer,
   Folio.app and the AppImage.
4. Version from one place (workspace Cargo.toml) into installer names, Info.plist, the Windows file version
   and the release title; SHA256SUMS; release notes generated from the commits since the previous release.
5. Code signing prepared and documented, not done: where the certificates' secrets would go and the exact
   steps for Windows (signtool or Azure Trusted Signing) and macOS (codesign + notarytool), each skipped
   cleanly when the secret is absent. Write docs/FIRMA.md in Spanish for the owner.
6. Keep cache use sensible: the three jobs should not rebuild from zero every night.
