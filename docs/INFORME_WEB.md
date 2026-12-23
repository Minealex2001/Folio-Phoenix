# Folio en el navegador: prueba de concepto (C5, fase 0)

2026-12-23. Responde a la fase 0 de `PLAN_WEB_MOVIL.md`, solo la parte web. Es **preparación**: nada de esto está en la app ni
en el servidor. La prueba se hizo en una copia aparte, ya borrada.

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

1. **C5a, sin nada visible:** `folio-store` detrás de una interfaz de ficheros y con `rusqlite` 0.44 en los tres sistemas; la CI
   compila y prueba el almacén en wasm.
2. **C5b, sin nada visible:** `folio-sync` con la red del navegador; prueba en CI de un navegador y un escritorio que convergen.
3. **C5c, visible:** entrar, abrir una libreta, páginas y editor, con maqueta antes.
4. **C5d:** el resto de «Web v1», modo «ordenador ajeno», integridad y versión firmada.

## Cómo repetirla

`rustup target add wasm32-unknown-unknown`; `gpui_platform` con `default-features = false` y `single_threaded_web()`;
`wasm-bindgen` de la misma versión que `Cargo.lock`; `sqlite-wasm-rs` 0.7 y `sqlite-wasm-vfs` 0.3 (`sahpool`) en un worker dedicado.
