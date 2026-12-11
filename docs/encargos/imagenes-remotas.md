# Encargo: Imágenes remotas: límite de caché y redirecciones a direcciones locales

Rama: `cloud/imagenes-remotas`. Este PR está abierto para que un agente lo recoja: el encargo completo está aquí y en `docs/encargos/imagenes-remotas.md`. No se fusiona solo; lo revisa el dueño.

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

CLAUDE.md lists as pending: «límite de caché de imágenes remotas y bloqueo de redirecciones locales».
Remote pictures are fetched in crates/app/src/attach.rs (fetch_remote: cache by address hash, size and
time limits, up to 4 redirects) and other code fetches user-supplied URLs too (calendar subscriptions in
cal_data.rs, bookmarks in bookmark.rs, paste of a URL). A page imported from somewhere else can carry any
address, so treat every URL as hostile.
1. One shared fetch policy, used by every place that requests a user-supplied URL (find them all and list
   them in the PR): http/https only; resolve the host and refuse loopback, private, link-local, CGNAT,
   multicast and unspecified addresses in IPv4 and IPv6 (including IPv4-mapped IPv6 and odd numeric
   spellings); apply the check to every redirect hop and to the address actually connected to, so DNS
   rebinding between check and connect cannot pass; no credentials in URLs; https to http downgrade
   refused for pictures. Decide and document what calendar subscriptions on a home network should do
   (a local CalDAV/ICS server is a legitimate case): if you allow it, it is an explicit per-source choice
   by the user, never the default. The updater (crates/update) already has its own stricter rules: leave
   it alone.
2. Cache with a limit: a size cap with least-recently-used eviction, an age limit, safe under two windows
   or a second instance, never following symlinks, never outside the cache folder; in an encrypted
   notebook say where cached pictures live and whether they are encrypted, and fix it if remote pictures
   of an encrypted notebook end up in plaintext on disk.
3. Privacy: a remote picture tells its server that the page was opened. Check what the old app did, and
   add the setting «Cargar imágenes remotas» (always / ask per page / never) in Ajustes with a placeholder
   block that loads on click, animated, Spanish; propose the default in the PR and leave it easy to
   change.
4. Decoding hostile images: limits on dimensions and decoded bytes before allocating, formats restricted
   to the ones Folio shows, SVG handled without fetching external references.
5. Ajustes: cache size shown and «Vaciar caché».
Tests against a local HTTP server: each refused address class, a redirect chain ending in loopback, a
rebinding resolver, oversized and slow bodies, a decompression bomb, eviction order, two processes
sharing the cache.
