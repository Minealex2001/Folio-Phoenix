# Encargo: Búsqueda en toda la libreta: comprobar que lo encuentra todo y completarla

Rama: `cloud/busqueda`. Este PR está abierto para que un agente lo recoja: el encargo completo está aquí y en `docs/encargos/busqueda.md`. No se fusiona solo; lo revisa el dueño.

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

The roadmap promises «Búsqueda en toda la libreta» for early access and marks it «Por revisar: existe
"Buscar o crear"; comprobar que cubre todo el contenido». The store has FTS5 over block text and page
titles (crates/store/src/search.rs); the UI is crates/app/src/search.rs. Read how the old app searched
(docs/referencia/busqueda-navegacion-estructura.md) and what it found that Folio does not. Another agent
works on performance: do not restructure the store beyond what search needs.
1. An audit with a test notebook holding one unique word in every kind of content: each block kind
   (paragraph, headings, lists, tasks and their fields: tags, assignee, notes, subtasks; code; table cells;
   callouts; bookmarks' title and URL; file and image names and captions; folded links and mentions),
   page properties, board column names, calendar events (title, place, notes, including subscribed
   calendars), meetings (title, transcript, speaker names), page history and trashed pages. The PR lists,
   per kind, found / not found before and after.
2. Index what is missing, kept up to date on every write path (edit, paste, import, bulk operations,
   restore from history or trash, calendar refresh, a finished transcription) and rebuilt safely if the
   index is absent or damaged; encrypted notebooks keep the index inside the encrypted database. If the
   schema changes it is a notebook format change: migration, and the automatic backup rule in CLAUDE.md.
3. Results that take you there: opening a hit scrolls to the block and highlights it (a transcript hit
   opens the meeting at that line, an event opens the calendar on its day), grouped by page with the kind
   shown; trashed pages only behind an explicit filter.
4. Queries people type: accents and case ignored (already), prefixes while typing, quoted phrases, words
   in any order, a sensible ranking (title over body, recent over old), and no syntax error ever shown
   for odd input (quotes, asterisks, emoji, CJK, very long text).
5. In the UI: filters by kind and by date if the old app had them or the audit shows they are needed,
   keyboard navigation, empty and error states, animations, light theme and «Reducir movimiento». Do not
   invent a new screen without a mockup: extend the existing one.
6. Speed stays fine on a notebook of 10 000 pages (crates/store/src/synth.rs): numbers in the PR.
Verify in the app under Xvfb with a temporary notebook, with screenshots in the PR.
