# Folio en el navegador

Es `crates/app` compilada a WebAssembly: la misma app, con lo que un navegador permite. `tools/web/build.sh <carpeta>` la deja
lista para servirse: son solo ficheros. Hay dos sitios desde los que se abre:

- **Cada Folio Cloud**, en su propia dirección (`--web-dir`; la imagen de Docker ya la trae). La página se conecta a ese servidor. Con una
  IP de casa, el navegador avisa del certificado la primera vez: es el del propio servidor.
- **`app.folio.com.es`**, en Cloudflare Pages (decidido por el dueño, 2026-12-23): `tools/web/build.sh <carpeta> site`.

## Despliegue (`.github/workflows/web.yml`)

- Un cambio en `master` actualiza la web de pruebas (rama `nightly` del proyecto de Pages).
  Está en <https://nightly.folio-web-6wm.pages.dev>. Ojo: `folio-web.pages.dev`, sin `-6wm`, es de otra persona.
- Otra rama, a mano y solo a la de pruebas: Actions › Release › Run workflow, la rama y «Sistemas» `web`.
- Una Beta o una Estable actualiza `app.folio.com.es` (rama `main`): la llama `release.yml`.
- Cloudflare Pages no admite ficheros de más de 25 MiB. El programa va comprimido y en trozos de 8 MiB (`folio-<huella>-NN.bin`),
  y la página los une: puede crecer sin tocar ese límite. Lo que sí crece es la descarga de la primera vez
  (23 MiB el 2026-12-23): vigilarla.

Preparación, una sola vez:

1. En Cloudflare, un token con un solo permiso: Cuenta › Cloudflare Pages › Editar.
2. En GitHub, Settings › Secrets and variables › Actions: `CLOUDFLARE_PAGES_TOKEN` y `CLOUDFLARE_ACCOUNT_ID`.
3. Tras la primera subida (crea el proyecto `folio-web`), en Cloudflare › `folio-web` › Custom domains: `app.folio.com.es`.

Sin los secretos no se sube nada; la página queda como artefacto de la ejecución.

## Al programar

`crates/app` compila también a wasm32, así que en él y en lo que usa:

- Ficheros con `folio_store::fs`, reloj con `web_time` y `clock::ago`, hilos con `crate::threads`, y elegir ficheros o usar el portapapeles
  con `crate::picker`. Nunca `std::fs`, `std::time::Instant`, `std::thread` ni `cx.prompt_for_paths`.
- Lo que un navegador no tiene no se enseña: `cfg!(target_arch = "wasm32")` donde se ofrece.
- Comprobarlo: `cargo check --target wasm32-unknown-unknown -p folio-app`.
