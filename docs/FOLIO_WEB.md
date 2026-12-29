# Folio en el navegador

Es `crates/app` compilada a WebAssembly: la misma app, con lo que un navegador permite. `tools/web/build.sh <carpeta>` la deja
lista para servirse: son solo ficheros. Hay dos sitios desde los que se abre:

- **Cada Folio Cloud**, en su propia dirección (`--web-dir`; la imagen de Docker ya la trae). La página se conecta a ese servidor. Con una
  IP de casa, el navegador avisa del certificado la primera vez: es el del propio servidor.
- **`app.folio.com.es`**, en Cloudflare Pages (decidido por el dueño, 2026-12-23): `tools/web/build.sh <carpeta> site`.

## Despliegue (`.github/workflows/release.yml`, `page` y `web`)

- Solo la sube la Release (dueño, 2026-12-29), no cada cambio en `master`: ahí la CI solo la comprueba.
- La web de pruebas (rama `nightly` del proyecto de Pages) está en <https://nightly.folio-web-6wm.pages.dev>. Ojo: `folio-web.pages.dev`, sin `-6wm`, es de otra persona.
- Otra rama, a mano y solo a la de pruebas: Actions › Release › Run workflow, la rama y «Sistemas» `web`.
- Una Nightly la sube a la de pruebas; una Beta o una Estable, a `app.folio.com.es` (rama `main`).
- Cloudflare Pages no admite ficheros de más de 25 MiB. El programa va comprimido y en trozos de 8 MiB (`folio-<huella>-NN.bin`),
  y la página los une: puede crecer sin tocar ese límite. Lo que sí crece es la descarga de la primera vez
  (23 MiB el 2026-12-23): vigilarla.

Preparación, una sola vez:

1. En Cloudflare, un token con un solo permiso: Cuenta › Cloudflare Pages › Editar.
2. En GitHub, Settings › Secrets and variables › Actions: `CLOUDFLARE_PAGES_TOKEN` y `CLOUDFLARE_ACCOUNT_ID`.
3. Tras la primera subida (crea el proyecto `folio-web`), en Cloudflare › `folio-web` › Custom domains: `app.folio.com.es`.

Sin los secretos no se sube nada; la página queda como artefacto de la ejecución.

## Qué tiene la web y qué no (dueño, 2026-12-23)

- **Quill, con la clave del usuario**: Mistral, OpenAI, Claude, Gemini, Meta y DeepSeek, directamente desde el navegador (los seis lo
  permiten). La clave se queda en el almacén de ese navegador. Sin modelos locales, MCP, Copilot, índice por significado ni
  precios estimados (la memoria sí aprende, con la nube o la clave): los proveedores no dejan que un navegador lea sus páginas de precios.
- **Solo en el escritorio**, con un diálogo que lleva a la página de descargas (`desktop_only.rs`): grabar reuniones y conectar calendarios.
  Los calendarios conectados en el escritorio sí se ven, en solo lectura y con lo que leyó la última vez.
- **Passkeys** con el diálogo del navegador, si la página es del dominio del servidor (`folio_sync::passkey::usable`).
- «Descargar Folio», fijo en la barra lateral. «Acerca de», sin actualizaciones: la web es siempre la última.
- **Instalable** (`folio.webmanifest`, `worker.js`): desde el propio navegador o, donde lo permite, menú › «Instalar como aplicación…».
  Abre sin conexión con la última versión que arrancó; con red, siempre la del servidor.
- **Ordenador ajeno** (`cloud/away.rs`): «Este ordenador no es mío» al entrar. La base de datos del navegador se borra y desde ahí todo vive en
  memoria; al cerrar o recargar la pestaña termina la sesión y el dispositivo se borra de la cuenta. Si la página muere sin avisar, el
  servidor lo hace al caducar esa sesión corta. No pasa por «Hazlo tuyo»: nada de lo elegido se guardaría.

## Que la página sea la que es

- **Integridad:** `tools/web/build.sh` pone el SHA-256 de cada fichero en `index.html`. El navegador (o `page.js`, para los trozos del
  programa) no carga uno que no cuadre. Un fichero nuevo de la página tiene que llevar su suma.
- **Firma:** la web de `master` lleva `folio-web.json`, firmado con la clave de las versiones (`folio-sign web`). El Folio de escritorio lo
  comprueba en Ajustes, «Folio en el navegador». La de otra rama y la de una imagen de Docker van sin firmar, y ahí lo dice.

## Al programar

`crates/app` compila también a wasm32, así que en él y en lo que usa:

- Ficheros con `folio_store::fs`, reloj con `web_time` y `clock::ago`, hilos con `crate::threads`, y elegir ficheros o usar el portapapeles
  con `crate::picker`. Nunca `std::fs`, `std::time::Instant`, `std::thread` ni `cx.prompt_for_paths`.
- Lo que habla con un modelo es `async`: `threads::job` / `job_for` y las funciones `_later` de `folio-llm` y `folio-quill`. El navegador
  tiene un solo hilo: esperar bloqueando lo para todo. En escritorio esas mismas funciones corren en su hilo.
- Lo que un navegador no tiene no se enseña: `cfg!(target_arch = "wasm32")` donde se ofrece.
- **Teléfono** (`phone.rs`): `tokens(cx).phone` es `Some(ancho)` por debajo de 600 px. Un ancho fijo de más de 340 px necesita ahí su
  límite. Lo que solo tiene sentido en una ventana ancha (atajos, dónde va la barra lateral) no se enseña. En escritorio se ve con
  `FOLIO_TEST_WINDOW=390x760` (debug).
- **Primer uso y diálogos en el teléfono** (dueño, 2026-12-24): la tarjeta del primer uso y todos los `Dialog` son hojas pegadas abajo;
  Quill se sienta en el borde de la suya. El código del correo tiene «Pegar código» y se queda con lo que haga falta de la frase copiada.
- **Teclado del teléfono:** en la web no llega en `insets().ime`; se pregunta con `folio_ui::touch::keyboard_height` / `covered`. La línea que
  se escribe se pone por encima (`PageView::keep_over_keyboard`).
- **Un solo hilo:** `folio_sync::rt::spawn_blocking` cede el paso a la pantalla cada 8 ms, y al añadir una libreta la instantánea entra en
  trozos (`JOIN_PART`). Lo que tarde y no espere en ningún sitio congela la web: partirlo.
- **Dedo** (`folio_ui::touch`): mantener pulsado llega como botón derecho, y mantener y mover, como un arrastre; no hace falta nada más. Lo que
  se arrastra sin esperar (un deslizador, un lienzo) lleva `touch::direct()`, y lo que solo sale al pasar el ratón, `touch::hidden` en vez
  de `.invisible()`. Un menú sobre un texto no le quita el foco.
- Comprobarlo: `cargo check --target wasm32-unknown-unknown -p folio-app`.
