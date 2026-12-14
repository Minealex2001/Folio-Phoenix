# Encargo: Avisos de fallo: registro local e informe con permiso

Rama: `cloud/avisos-de-fallo`. Este PR está abierto para que un agente lo recoja: el encargo completo está aquí y en `docs/encargos/avisos-de-fallo.md`. No se fusiona solo; lo revisa el dueño.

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

The roadmap (docs/ROADMAP.md, part 2) lists «Avisos de fallo» as not started: a local error log and a way
to send it with permission. Owner's decisions: no usage statistics, crash reports OFF by default, nothing
leaves the machine without the user seeing it. The old app had telemetry and automatic crash reports on
by default (docs/referencia/plataforma-y-distribucion.md); Folio does the opposite. There is no Folio
server: do not invent one and do not add any network call that sends a report.
1. A local log in the app's data folder (never inside a notebook): levels, size-capped rotation, written
   from one place. Privacy by construction, with tests: no note text, page titles, notebook names,
   passwords, keys or audio ever reach it, and the user's home directory is replaced in every path.
2. A panic hook and a clean/unclean exit marker for the app, plus what the meeting worker already reports
   (worker_crashed): each crash leaves a report file with version, channel, system, GPU backend, the
   panic message and backtrace, and the last log lines, scrubbed as above. A panic while a notebook is
   open must not lose what the writer had queued: check what happens today and say so.
3. On the next start after a crash: a dialog (folio-ui components, animated, respecting «Reducir
   movimiento», Spanish) that shows exactly what the report contains and offers «Copiar», «Guardar como…»
   and «Abrir un aviso en GitHub» (opens the browser on a new issue of this public repository with only
   the version and system pre-filled; the user pastes the report). Dismissing is one click and it never
   nags twice for the same crash.
4. Ajustes: where the log lives, open the folder, copy the last report, clear logs; plus the «Informes de
   fallo» switch from the first-use mockup (crates/ui/mockup/onboarding/NOTAS.md) wired to something real:
   with it on, the dialog is prepared automatically after a crash; with it off, reports are still written
   locally but nothing is offered. Per-system wording through wording.rs.
5. Issue templates in .github/ISSUE_TEMPLATE (bug report and request, Spanish) so «un sitio donde avisar
   de fallos y pedir cosas» exists.
6. A debug-only way to provoke a panic (environment variable) so the whole path is tested: unit tests for
   scrubbing and rotation, and an Xvfb run in tools/ci/smoke.sh that crashes the app, restarts it and
   checks the dialog was offered and the report has no path under the home directory.
Screenshots of the dialog and the settings section, taken under Xvfb, go in the PR.
