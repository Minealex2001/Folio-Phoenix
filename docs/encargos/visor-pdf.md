# Encargo: Visor de PDF dentro de la página

Rama: `cloud/visor-pdf`. Este PR está abierto para que un agente lo recoja: el encargo completo está aquí y en `docs/encargos/visor-pdf.md`. No se fusiona solo; lo revisa el dueño.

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

The old app had a PDF block that showed the document inside the page (docs/referencia/medios.md and
editor-y-bloques.md); in the new Folio a PDF is only a file card that opens outside
(crates/app/src/file_block.rs). Build the viewer. No web view, and no PDF engine that needs a system
install.
1. Choose the renderer with licences and sources cited: a pure-Rust one if its fidelity is good enough,
   or PDFium (BSD/Apache) shipped with the three installers; measure fidelity and speed on a corpus of
   public test PDFs (text, scans, forms, CJK, right-to-left, huge pages, 1 000+ pages, damaged and
   encrypted files) and put the table in the PR. If a native library is shipped, release.yml and the
   third-party notices include it, and the viewer runs out of the UI process or is otherwise proven not
   to take Folio down on a malformed file (PDF is hostile input: fuzz it).
2. The block: first pages inline with a set height, scroll inside, page n of m, zoom, fit width, a
   full-screen view like the board has, thumbnails, text selection and copy, search inside the document,
   links inside the PDF, open outside, «Guardar como…». A password-protected PDF asks for it and does not
   store it. Rendering happens off the UI thread, only for visible pages, with a bounded cache; in an
   encrypted notebook nothing decrypted is written to disk.
3. Where it comes from: dropping or pasting a PDF offers «Ver en la página» or «Como archivo» (remember
   the choice), a file block can be turned into a viewer and back, the slash menu has it. The old app's
   PDF blocks import as viewers.
4. Notebook search finds text inside attached PDFs (coordinate with the search task on cloud/busqueda:
   expose a text-extraction function and leave the indexing hook small if that branch is not merged),
   and exports keep the PDF as an attachment with a link.
5. Annotations if the old app had them (check «Importar PDF con anotaciones» in the plan's inventory):
   read and show existing highlights and notes; creating them is out of scope unless small.
6. Animations (page turns, zoom, entering full screen), «Reducir movimiento», both themes, per-system
   wording.
Other agents edit block_cards.rs, kinds.rs and slash.rs for other block kinds: put the viewer in its own
files and keep the edits to those three small. Verify in the app under Xvfb with screenshots, and give
memory and time numbers for a 1 000-page document.
