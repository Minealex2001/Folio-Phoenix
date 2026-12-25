# Encargo: Rendimiento con una libreta grande: medir, fijar límites y arreglar

Rama: `cloud/libreta-grande`. Este PR está abierto para que un agente lo recoja: el encargo completo está aquí y en `docs/encargos/libreta-grande.md`. No se fusiona solo; lo revisa el dueño.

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

The roadmap lists «Rendimiento con una libreta grande» as never measured, and docs/PLAN_MIGRACION.md
(«Bugs y pendientes abiertos») lists: slow first frame on huge pages, an imprecise scrollbar until rows
are measured, a ~60 px scroll jump while typing seen once, renumbering of the whole page after many
insertions at one point, duplicated or empty block ids inherited from the v1 format. Measure first, then
fix what the numbers show. Do not change search behaviour (another agent owns crates/store/src/search.rs
and crates/app/src/search.rs) and do not change the notebook format.
1. A reproducible big notebook: extend the existing generators (crates/store/src/synth.rs,
   tools/gen_stress_vault.py, crates/app/src/stress.rs) to produce 10 000 and 50 000 pages with realistic
   shape (deep tree, links, tasks, boards, calendar events, meetings with long transcripts, attachments),
   plain and encrypted, from a seed. Invented content only.
2. Measure, on the CI runners and on your machine, with the existing benches (crates/store/examples) and
   new ones where missing: cold start to first frame, opening the notebook, opening a huge page, typing
   latency, sidebar expand, «Buscar o crear», Tareas, calendar month, graph, backup, export, memory at
   rest. Under Xvfb for what needs a window (perf.rs has --bench-open). Write docs/RENDIMIENTO.md in
   Spanish with the table, the method and the machine.
3. Set a budget per measure and fix what misses it, biggest first; each fix with its before/after number.
   Then the listed bugs: reproduce each with a test or a script, fix it or say exactly why it could not be
   reproduced.
4. A regression guard in CI that is not flaky: counts and complexity (queries per action, rows loaded,
   allocations) rather than wall-clock thresholds on shared runners.
5. Anything that scales worse than linearly with pages or blocks is a finding even if it is fast today:
   list them.
