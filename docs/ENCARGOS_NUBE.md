# Encargos para agentes en la nube

Tres encargos independientes, pensados para ejecutarse en la nube (máquinas Linux sin pantalla: compilan y
pasan tests, pero no pueden abrir Folio en Windows ni en macOS). Cada uno trabaja en su rama `cloud/<tema>`
y abre un PR contra `master`; nada se fusiona solo. Cada subida a `cloud/**` genera instaladores como
artefactos de la compilación «Release», sin publicarlos.

Para lanzar uno: pegar su texto tal cual como primer mensaje de una sesión sobre este repositorio.

## Texto común (va al principio de los tres)

```text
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
```

## 1. Actualizador — rama `cloud/actualizador`

```text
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
```

## 2. Distribución — rama `cloud/distribucion`

```text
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
```

## 3. Plataformas — rama `cloud/plataformas`

```text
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
```
