# Encargo: Desbloqueo rápido de libretas cifradas (Windows Hello, Touch ID, llavero)

Rama: `cloud/desbloqueo-rapido`. Este PR está abierto para que un agente lo recoja: el encargo completo está aquí y en `docs/encargos/desbloqueo-rapido.md`. No se fusiona solo; lo revisa el dueño.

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

The old app could unlock an encrypted notebook with Windows Hello or biometrics by keeping the data key
in the operating system's secure store (docs/referencia/seguridad-libreta.md, S4); the new Folio always
asks for the password. The approved security mockup is crates/ui/mockup/seguridad/index.html (see
«Desbloqueo» and «Ajustes»). The store already has key slots, including external ones
(crates/store/src/encrypted.rs: add_external_slot, remove_slot, slots). Passkeys are out of scope.
1. Design first, in docs/ in Spanish, with official sources cited: how the data key is protected on each
   system so that it is released only after the user proves presence. Windows: Windows Hello
   (UserConsentVerifier / KeyCredentialManager, or DPAPI-NG bound to Hello); macOS: Keychain item with an
   access control requiring biometry or the device password (Touch ID); Linux: Secret Service (libsecret /
   KWallet through the portal or the D-Bus API), where there is no biometry and the protection is the
   session keyring: say so honestly in the UI. State for each what an attacker with the disk, or with the
   unlocked session, can and cannot do, and prefer wrapping the key in an external slot over storing the
   raw data key.
2. One interface in the app with a module per system behind #[cfg], like tray.rs or autostart.rs; the
   rest of the code does not know the system. A system that cannot offer it reports why (no Hello set up,
   no keyring running) and the option shows that reason instead of failing.
3. In the app: «Desbloqueo rápido» per notebook in its security settings (turning it on asks for the
   password and for the system prompt), the button on the lock screen, and the fall-back to the password
   always present. It is revoked when the notebook goes to the trash or is deleted, when a slot is
   removed, and offered again after a password change according to what you decide and document. Automatic
   lock, the attempt limiter and «Bloquear ahora» keep working; quick unlock never bypasses the limiter.
   Nightly and Stable/Beta never share entries (build identity).
4. Nothing about it in backups: a restored or copied notebook on another machine simply asks for the
   password.
5. Tests: the slot logic and revocation paths with a fake secure store on the three systems; on Linux CI
   a real Secret Service (gnome-keyring under dbus-run-session) end to end under Xvfb with screenshots; on
   macOS CI whatever the runner's keychain allows without biometry. Windows Hello and Touch ID themselves
   cannot run in CI: label them «solo compila» and write the owner's manual test steps.
