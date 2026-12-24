# Folio en el navegador: prueba de concepto (C5, fase 0)

> Decidido por el dueño (2026-12-23): la dirección es `app.folio.com.es`. Se puede usar sin cuenta; entonces todo vive en el navegador y se pierde al
> borrar sus datos, con un aviso claro. Falta la maqueta.

2026-12-23. Responde a la fase 0 de `PLAN_WEB_MOVIL.md`, solo la parte web. La prueba se hizo en una copia aparte, ya borrada. Lo que
ha salido de ella está en «Hecho después»; sigue siendo **preparación**: no hay nada visible.

## Conclusión

**Se puede hacer la web con el mismo código que el escritorio.** `folio-ui` se dibuja en el navegador y `folio-store` guarda allí
una libreta cifrada. No hace falta el plan B (otra interfaz en TypeScript). Lo que queda no es una duda técnica, es trabajo:
separar de la app lo que hoy da por hecho un escritorio.

## Qué se probó

Chromium sin ventana en Linux, sin tarjeta gráfica (WebGL2 por software). **Sin probar:** Firefox, Safari, móviles, WebGPU, un
teclado o un IME de verdad, y la fluidez.

| Pregunta | Resultado |
|---|---|
| ¿GPUI 0.3.0 trae la web? | Sí, `gpui_platform_web`, que ya estaba en nuestro `Cargo.lock`. No hay que subir de versión |
| ¿Hace falta WebGPU? | No: si no hay, pasa solo a WebGL2 (es lo que se vio) |
| ¿Se ve igual? | La galería de `folio-ui` sale con letras, iconos y colores; la rueda y las teclas funcionan, y el tema claro también |
| Descarga | Galería: 16,8 MB; 5,1 MB con brotli. Almacén: 9,7 MB; 2,4 MB con brotli. Sin pasar `wasm-opt`. La app entera será mayor: sin medir |
| Arranque | Unos 145 ms en cargar e iniciar la galería, desde el mismo equipo (sin contar la descarga) |
| Escribir | Texto, acentos, composición simulada (tipo IME), emoji y borrar, bien, con el ejemplo de campo de texto de GPUI; el editor de Folio, sin probar |
| Libreta cifrada | `folio-store` con SQLCipher sobre OPFS: crear, cerrar, recargar la página y volver a abrir; clave errónea, rechazada; ni texto ni cabecera de SQLite en claro en el disco; comprobación de coherencia sin fallos |
| Formato y claves de Folio Cloud | `folio-cloud-proto` pasa `cargo check` para wasm; sin ejecutar |

Tiempos del almacén, con una libreta de 100 bloques:

| Operación | Tiempo |
|---|---|
| Abrir con contraseña (Argon2id, perfil equilibrado) | unos 140 ms |
| Abrir la libreta | 25 a 110 ms |
| Cargar una página | 3 a 15 ms |
| Buscar | 15 a 30 ms |
| 5.000 filas de `kv` en una transacción | 0,4 a 0,9 s |
| Una edición suelta, diario `TRUNCATE` | 45 a 65 ms |
| Una edición suelta, `WAL` exclusivo o diario en memoria | 13 a 27 ms |

Las ediciones sueltas son lo lento, y no por el disco: sin `fsync` tardan parecido, y compilar para velocidad no cambia nada. Hay
que agruparlas, y el almacén va en un worker, así que no paran la interfaz. Con libretas grandes, sin medir.

## Qué hay que cambiar

1. **Letras:** en la web no hay letras del sistema y GPUI se cae si no encuentra una. Folio tiene que llevar la monoespaciada y
   no usar nunca la del sistema. Japonés, chino y coreano salen como recuadros: probar `CanvasFontFallback::EmojiAndCjk` (GPUI lo
   describe como aproximado) o llevar una letra propia.
2. **Hora:** `std::time::Instant` y `SystemTime` fallan en el navegador; `web-time` tiene la misma interfaz.
3. **Almacén:**
   - `rusqlite` 0.37 → 0.44 (`ffi-sqlite-wasm-rs`, `sqlcipher`), y declarar a mano `sqlite3_key`.
   - Una sola conexión por libreta y `locking_mode=EXCLUSIVE` antes de la primera lectura. En escritorio se abren lectores
     aparte: en la web, todo pasa por el worker.
   - Cabecera de claves, adjuntos, copias y marcas usan `std::fs`: van detrás de una interfaz, con OPFS en la web.
   - Dos pestañas a la vez: OPFS solo deja una. La segunda tiene que decirlo o hablar con la primera.
4. **Sincronización:** `folio-sync` usa hilos, `tokio`, `ureq` y `rustls`: red del navegador detrás de una interfaz.
5. **App:** unos 95 de los 313 ficheros de `crates/app/src` usan ficheros, hilos, procesos o red. GPUI en la web tiene una sola
   ventana (la flotante de reuniones no existe allí), y no abre los selectores de ficheros ni guarda claves en un llavero.
6. **Hilos:** el modo con varios hilos de GPUI pide Rust nightly. La prueba usa el de un hilo.
7. **Accesibilidad:** no se encontró soporte de lectores de pantalla en la plataforma web de GPUI 0.3.0. Límite conocido.

## Orden propuesto

1. **C5a, sin nada visible (hecha):** `folio-store` detrás de una interfaz de ficheros y con `rusqlite` 0.44 en los tres sistemas; la CI
   compila y prueba el almacén en wasm.
2. **C5b, sin nada visible (hecha):** `folio-sync` con la red del navegador; prueba en CI de un navegador y un escritorio que convergen.
3. **C5c, visible:** entrar, abrir una libreta, páginas y editor, con maqueta antes.
4. **C5d:** el resto de «Web v1», modo «ordenador ajeno», integridad y versión firmada.

## Hecho después: C5a y C5b (2026-12-23)

Los mismos `folio-store` y `folio-sync` del escritorio, compilados para el navegador. Van en un worker.

- **Almacén:** `folio_store::web::start` abre el almacenamiento (OPFS); `folio_store::fs` son los ficheros de al lado (claves, adjuntos).
  En la web toda libreta va cifrada y solo se abre una vez.
- **Sincronización:** `rt.rs` tiene el reloj y las tareas del navegador, y `transport/web.rs` su `fetch` y su WebSocket. `Account::join_in` trae
  una libreta a un almacén cifrado.
- **No están en la web:** el buzón de las libretas bloqueadas, los diálogos de passkey del sistema (en la web los da el propio navegador; C5c) y
  los servidores con huella: el navegador no la puede comprobar. Un servidor propio necesita un nombre con certificado para usarse desde la web.
- **Los secretos solo están en memoria:** al cerrar la pestaña se pierden y al volver a entrar es otro dispositivo de la cuenta. Si se
  recuerdan, y cómo, se decide en C5c.
- **La página y el servidor van en la misma dirección.** Si se separan, el servidor tendrá que permitirlo (CORS).

**Pruebas** (`tools/ci/web-check.sh`, en la CI; crate `crates/web-check`), en Chromium:

- Crear, cerrar la página y volver a abrir; contraseña equivocada; cambiarla; historial, búsqueda y un adjunto de 1 MB.
- Cerrar el worker mientras escribe, tres veces: todo lo que dijo que había guardado, está.
- Una segunda pestaña recibe un error claro y no estropea nada.
- En el disco no hay nada legible.
- Un navegador y un equipo con la misma libreta, contra el servidor de verdad: entrar con código y contraseña, traer la libreta y su imagen,
  escribir en los dos sentidos, escribir los dos sin conexión y cerrar la pestaña con algo recién escrito.

| Medido aquí | |
|---|---|
| Entrar y tener la libreta (pequeña) | 1 s |
| Un cambio, de un lado al otro | unos 0,4 s |
| Un bloque nuevo, escrito suelto | 16 a 26 ms |
| Descarga del almacén y la sincronización | 14,3 MB sin comprimir ni pasar `wasm-opt` |

Sin probar entonces: Firefox y Safari (hecho el 2026-12-24, ver `docs/PLAN_FOLIO_CLOUD.md`), libretas grandes, y quedarse sin espacio en el navegador.

## Hecho después: C5c, Folio entero en el navegador (2026-12-23)

`crates/app` compila a wasm32 y arranca en Chromium. Cómo se compila, se sirve y se despliega: `docs/FOLIO_WEB.md`. Lo que cambia sobre
lo de arriba:

- **Un solo hilo, sin worker.** El almacén vive en memoria y se guarda en IndexedDB, una transacción por vuelta del bucle; una libreta
  solo se abre en una pestaña a la vez (Web Locks). `sahpool` ya no se usa.
- **Los secretos se recuerdan**, cifrados en IndexedDB con una clave AES-GCM que el navegador no deja sacar.
- **Sin cuenta también funciona**: todo vive en ese navegador y un aviso fijo en la barra de estado lo dice.
- **La página de un Folio Cloud usa ese servidor**; la de `app.folio.com.es`, el de Folio, y se puede escribir otro que tenga certificado.
  El servidor solo admite llamadas de otra página si es la web de Folio (`cloud-server/src/site.rs`).
- **No están en la web:** Quill, grabar reuniones, copias en una carpeta, cuentas de calendario, passkeys, libretas bloqueadas al día y
  todo lo que es del sistema (bandeja, inicio automático, actualizador).

## Cómo repetirla

`rustup target add wasm32-unknown-unknown`; `gpui_platform` con `default-features = false` y `single_threaded_web()`;
`wasm-bindgen` de la misma versión que `Cargo.lock`; `sqlite-wasm-rs` 0.7 y `sqlite-wasm-vfs` 0.3 (`sahpool`) en un worker dedicado.
