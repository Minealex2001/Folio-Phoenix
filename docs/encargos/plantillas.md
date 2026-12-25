# Encargo: Plantillas de página

Rama: `cloud/plantillas`. Este PR está abierto para que un agente lo recoja: el encargo completo está aquí y en `docs/encargos/plantillas.md`. No se fusiona solo; lo revisa el dueño.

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

The roadmap promises «Plantillas de página» and the new Folio has none. The old app's behaviour is in
docs/referencia/paginas-historial-papelera.md (P4) and editor-y-bloques.md (the template_button block and
the three «smart» templates of the slash menu): local gallery, create a page from a template, save a
page as a template, import/export of .folio-template files. Community templates need a server: out of
scope, and nothing in the UI may hint at them.
1. Mockup first: this is a new screen, and the owner validates mockups. First commit:
   crates/ui/mockup/plantillas/index.html in the style of the other mockups (gallery, preview, «Guardar
   como plantilla», the entry points, empty state, both themes), with a NOTAS.md of the decisions and of
   what differs from the old app. Then build it; the owner reviews mockup and result together, so keep
   the UI in few files that are easy to change.
2. Data: templates belong to the installation, not to a notebook (say where they live per system, via
   paths.rs), and a template taken from an encrypted notebook is stored in plaintext only after the user
   is told so. A template keeps blocks of every kind, page icon and properties, sub-pages if the user
   includes them, attachments by content; ids are new on every use; links inside the template point to
   the copies. Variables for the date and the title if the old app had them.
3. Use: «Desde plantilla…» where a page is created (sidebar, «Buscar o crear», Inicio), «Guardar como
   plantilla» in the page menu, search and categories in the gallery, preview before using, edit, rename,
   delete with undo, import and export of .folio-template compatible with the old app's files (generate
   fixtures with the old app's code as tools/old-vault-fixtures does), file association for
   .folio-template on the three systems through file_assoc.rs.
4. A built-in starter set written for Folio in Spanish (meeting notes, weekly plan, project, daily note,
   reading notes… decide with the old app's categories in view), good enough to be the first thing a new
   user sees; the first-use flow may offer them if it fits the approved onboarding mockup without adding
   a screen.
5. The template_button block: a button inside a page that inserts a set of blocks, editable in place.
6. Daily note, if the old app had one or the mockup review shows it belongs here: a command that opens
   today's page from a chosen template. If you leave it out, say why.
Tests for cloning (ids, links, attachments, sub-pages), old-format files, hostile files (huge, cyclic,
wrong version). Verify in the app under Xvfb with screenshots. Animations and «Reducir movimiento».
