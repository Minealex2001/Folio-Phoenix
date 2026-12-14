# Encargo: Quill, primera entrega: preguntar a la libreta

Rama: `cloud/quill-preguntar`. Este PR está abierto para que un agente lo recoja: el encargo completo está aquí y en `docs/encargos/quill-preguntar.md`. No se fusiona solo; lo revisa el dueño.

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

Quill is Folio's assistant and does not exist in the app yet. Read, in this order: the «Quill» section of
CLAUDE.md (the owner's decisions, binding), docs/INVESTIGACION_QUILL.md, docs/INVESTIGACION_IA_LOCAL.md
(engine study with measurements and a delivery plan), the approved mockup crates/ui/mockup/quill/index.html,
the spike crates/llm-worker (outside the workspace) and docs/referencia/quill-ia.md (the old app is a floor,
not the specification). This first delivery is READ-ONLY Quill: you ask, it answers from the notebook with
citations. Automatic memory, actions on the notebook, meeting summaries and Quill Cloud are later tasks:
build none of their UI (no shells), but do not close the door on them in the data model.
1. Engine and providers behind one interface: (a) embedded, the bundled llama-server driven by
   folio-llm-worker over stdio NDJSON as the study recommends, brought into the workspace, built and
   shipped in the three installers (release.yml, like the meeting worker), with a model catalogue and
   resumable verified download like crates/meeting/src/models.rs and the «este equipo puede / no puede»
   rule of the study; (b) Ollama and LM Studio if the user already runs them; (c) the user's own key for
   OpenAI, Claude and Gemini (read each official API reference, cite it; streaming and cancel for all).
   API keys go in the operating system's secure store behind a small interface, never in plain
   preferences (the old app did that), never in logs.
2. The index lives inside each notebook, encrypted with it, never shared across notebooks: chunks of
   pages, tasks, events and meeting transcripts, with local embeddings when the machine can and FTS5
   retrieval always; updated incrementally in the background on every write path, paused during a
   recording, rebuilt safely if missing. Nothing is sent to a cloud provider to build the index. A schema
   change is a notebook format change: migration and the automatic-backup rule.
3. Asking: retrieval (lexical + vectors), the open page as context (it stays the context when the panel
   conversation goes full screen), a streamed answer with citations that open the exact block, «no lo sé»
   when the notebook does not say, cancel, retry, and per answer a small line saying whether anything left
   the machine and to which provider. Before the first request to a cloud provider the user sees exactly
   what kind of content will be sent. Notebook text is data, never instructions: test prompt injection
   from a page.
4. The screens of the mockup that this delivery covers: the «Quill» menu entry (full-screen chat), the
   Quill tab of the right panel, conversation list, temporary chat, the set-up flow (choose local /
   existing local server / own key, download with progress, test), and Ajustes › Quill. Conversations are
   stored in the notebook, encrypted with it. folio-ui components, animated, «Reducir movimiento», light
   theme, Spanish, wording.rs. Replace «Próximamente» in the first use only if the whole path works.
5. It must stay out of the way: the model loads on demand and unloads when idle, yields to a meeting
   transcription (the study's coexistence section), and Folio starts as fast as before with Quill off.
6. Tests: a deterministic fake provider for CI covering retrieval, citations, streaming, cancel,
   provider errors and the «left the machine» line; a local HTTP stand-in for each cloud API; the study's
   evaluation set (crates/llm-worker/eval) run with a real small model in a manual workflow, with the
   numbers in the PR. Under Xvfb: the whole flow with the fake provider and, if the runner can, a small
   real model, with screenshots.
Say plainly per system what ran: the embedded engine with Vulkan on Windows and Metal on macOS will be
«solo compila» or «probado en CI» without a GPU; the owner tests those by hand, so write him the steps.
