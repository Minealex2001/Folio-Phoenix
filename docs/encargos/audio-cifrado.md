# Encargo: Reuniones en libretas cifradas: audio sin descifrarlo entero en memoria

Rama: `cloud/audio-cifrado`. Este PR está abierto para que un agente lo recoja: el encargo completo está aquí y en `docs/encargos/audio-cifrado.md`. No se fusiona solo; lo revisa el dueño.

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

CLAUDE.md lists as pending: in encrypted notebooks a meeting's audio is decrypted whole into memory
because folio-store has no encrypted reader that can seek. Encrypted attachments are already stored in
chunks («FAT1» + chunks, crates/store/src/encrypted.rs and attachments.rs). Build the reader and use it.
Do not change the on-disk format unless it is truly impossible otherwise; if you must, CLAUDE.md requires
an automatic backup before any format change and old files must keep opening.
1. In folio-store: a Read + Seek over an encrypted attachment that decrypts only the chunks it needs,
   authenticates every chunk (a truncated, reordered or swapped chunk is an error, never silent garbage),
   keeps at most a small bounded cache in memory, and zeroizes what it held. The same API over a plain
   notebook so callers do not branch.
2. Use it everywhere meeting audio is read: playback by pieces and seeking (meeting_page.rs and friends),
   re-transcription and speaker separation through the worker, export, backup. Find every place that reads
   a whole attachment into a Vec and say for each whether it now streams or why it stays.
3. Recording into an encrypted notebook: check what is written to disk while recording and after an
   interrupted recording; no plaintext audio may be left on disk in an encrypted notebook, including temp
   files handed to the worker. If it is today, fix it or describe exactly what remains and why.
4. Tests with synthetic audio only (generated tones or TTS; never real recordings): random seeks compared
   with the plaintext, corrupted/truncated/reordered chunks, a multi-hour file with a memory ceiling
   asserted, wrong key. A benchmark in crates/store/examples with numbers in the PR.
5. Under Xvfb with FOLIO_FAKE_MEETING=1 and an encrypted temporary notebook: record, stop, play, seek,
   and show the peak memory before and after this change.
