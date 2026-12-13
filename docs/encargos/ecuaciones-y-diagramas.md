# Encargo: Bloques de ecuación (LaTeX) y de diagrama (Mermaid)

Rama: `cloud/ecuaciones-y-diagramas`. Este PR está abierto para que un agente lo recoja: el encargo completo está aquí y en `docs/encargos/ecuaciones-y-diagramas.md`. No se fusiona solo; lo revisa el dueño.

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

The old app rendered LaTeX equations and Mermaid diagrams (docs/referencia/editor-y-bloques.md and the
Flutter code); in the new Folio both block kinds fall into the generic «Other» card
(crates/app/src/model.rs, block_cards.rs) and show their source. Make them real blocks. There is no web
view in Folio and none may be added: rendering is native.
1. Research and choose, with licences and sources cited, a pure-Rust or statically linkable path from
   source to vector shapes for each: LaTeX maths (for example a TeX-maths layout crate, or Typst's maths
   through a LaTeX-to-Typst translation) and Mermaid (a Rust renderer if one is good enough; otherwise
   implement the diagram types people use most and say which are missing). Measure coverage against a
   corpus you write (at least 150 formulas and 60 diagrams covering what the old app accepted) and put the
   table in the PR. Anything unsupported shows the source with a clear message, never a blank block or a
   panic; hostile input (huge, deeply nested, endless loops) is bounded in time and memory.
2. Equation block and inline equation ($…$ inside text, if the old app had it): click to edit the source
   with live preview, errors pointed at their position, numbering if the old app had it, baseline and size
   following the text, colours from the theme tokens (dark, light, accent), crisp at every interface
   scale.
3. Mermaid block: source editor with live preview (debounced, rendered off the UI thread), fit to width,
   zoom and pan, full-screen view like the board has, theme colours.
4. Everywhere a block goes: slash menu, Markdown shortcuts and paste ($$ and ```mermaid fences), import
   from Markdown/Obsidian/Notion and the old Folio, export to Markdown, HTML and PDF (as vectors or sharp
   images, not source), search (the source is indexed), history, copy as image.
5. Performance: a page with 200 equations scrolls like any other (cache by source and theme; nothing
   rendered off screen); numbers in the PR.
6. Animations for entering and leaving edit mode and for the preview, respecting «Reducir movimiento».
Other agents edit block_cards.rs, kinds.rs and slash.rs for other block kinds: put each new kind in its
own file and keep the edits to those three small. Verify in the app under Xvfb, with screenshots of both
themes in the PR.
