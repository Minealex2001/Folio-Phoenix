# Folio Cloud: desarrollo (fase C2a)

Cómo arrancar el servidor de desarrollo, cómo correr las pruebas y dónde queda cada cosa. El plan está en
`docs/PLAN_FOLIO_CLOUD.md`; esto es solo la parte práctica. Todavía no hay interfaz: la app no usa nada de esto.

## Las piezas

| Crate | Qué es | Depende de |
|---|---|---|
| `crates/cloud-proto` (`folio-cloud-proto`) | Protocolo y criptografía: mensajes, sellado, claves, relleno | nada de tokio ni de ficheros (sirve tal cual para web y móvil) |
| `crates/cloud-server` (`folio-cloud`, binario `folio-cloud`) | El servidor: tokio, axum, SQLite en WAL, blobs en disco | `folio-cloud-proto` |
| `crates/sync` (`folio-sync`) | El motor del dispositivo: cola de salida, lotes, WebSocket, instantáneas, adjuntos | `folio-cloud-proto`, `folio-store` |
| `crates/store/src/crdt/sync.rs` | Lo que el motor le pide al almacén (cola, instantánea, miembros, adjuntos) | |

La frontera de portabilidad es `folio-cloud-proto`: todo lo que necesitan web y móvil para hablar con el servidor y abrir
lo que baja. `folio-sync` es el lado de escritorio (tokio, sockets, SQLite).

## Arrancar el servidor de desarrollo

Desde la raíz de `Octavo`, en PowerShell (como todo lo demás, con `./x.ps1`):

```powershell
pwsh -NoProfile -File ./x.ps1 run -p folio-cloud -- --dev --data-dir $env:TEMP\folio-cloud-dev
```

- Escucha en `127.0.0.1:8787` (`--listen 127.0.0.1:0` elige un puerto libre). Cuando está listo escribe
  `listening on <dirección>` en la salida estándar.
- `--dev` activa las **cuentas de desarrollo**: `POST /dev/login` crea una cuenta a partir de un correo, sin passkey ni
  código, y `POST /dev/notebooks/{id}/members` añade miembros. Sin `--dev` esas rutas no existen. Lo dice `--help` y lo
  avisa el registro al arrancar. Nunca en un servidor público.
- Solo `http://` y `ws://` en C2 (TLS llega con C3, detrás de Caddy).
- `--help` lista los límites: tamaño de lote, de instantánea y de adjunto, lotes por segundo y cuenta, cuota (de momento
  solo un tope fijo), cada cuántos lotes se pide una instantánea, retención y cada cuánto se compacta.
- `GET /status` (sin sesión) devuelve versión, conexiones abiertas y memoria del proceso (`rss_bytes`).

### Dónde quedan los datos

Todo dentro de `--data-dir` (usar siempre una carpeta temporal y borrarla al acabar):

- `folio-cloud.db`: SQLite en WAL. Cuentas, dispositivos (con su clave pública), sesiones (solo el hash del token),
  libretas, miembros, lotes sellados, contadores por dispositivo, instantáneas y blobs (solo metadatos).
- `blobs/snap/<libreta>/…` y `blobs/blob/<libreta>/<id>`: instantáneas y adjuntos sellados.
- `logs/`: registro (en inglés, ids y tamaños, nunca contenido).

En el dispositivo, `folio-sync` guarda:

- `<datos>/cloud/device.json`: id del dispositivo, su clave Ed25519 y el último contador usado. **Solo en C2**; en C3 la
  clave privada pasa al llavero del sistema detrás del mismo `DeviceKeyStore`.
- En la propia libreta (kv, nunca se sincroniza): `local.sync.notebook`, `local.sync.cursor`, `local.sync.counters`,
  `local.sync.outbox_acked` y `local.sync.blob.<hash>`.

Después de publicar o unirse, la libreta trabaja como el miembro de la cuenta: hay que abrirla con
`StoreOptions.member = <id de cuenta>` (el miembro implícito `local` ya no existe en su tabla).

## Pruebas

```powershell
pwsh -NoProfile -File ./x.ps1 test -p folio-cloud-proto -p folio-cloud -p folio-sync
pwsh -NoProfile -File ./x.ps1 test -p folio-store --lib -- crdt::sync roles
```

- `folio-cloud-proto`: sellado (ida y vuelta de cada tipo, tramos de relleno, manipulación, claves equivocadas,
  descompresión acotada, contadores repetidos) y protocolo (versión mayor desconocida rechazada, campos nuevos ignorados).
- `folio-sync`: fichero del dispositivo y el motor contra el relé en memoria (`MemoryHub`).
- `folio-cloud/tests/sync.rs`: arranca el binario real con `--dev --listen 127.0.0.1:0` en una carpeta temporal y prueba
  con dos y tres dispositivos (cada uno, una libreta `folio-store` y su motor): ediciones a la vez de texto, bloques, una
  base de datos y un lienzo; un dispositivo sin conexión que sigue editando y vuelve; el conflicto «borrar contra editar»
  igual en los dos lados; un lector que recibe pero cuyo envío rechaza el servidor (y un lote firmado por otro
  dispositivo); un tercer dispositivo que entra con instantánea y lotes después de una compactación; un dispositivo que
  vuelve con un cursor anterior a lo compactado y toma la instantánea; un adjunto de ida y vuelta (y que el servidor lo
  guarda en un tramo de 64 KiB); reiniciar el motor y seguir desde el cursor.
- La CI corre estas pruebas en Windows, macOS y Linux (`tools/ci/scope.sh`, lista `pure`).

### Prueba de carga (no corre sola)

```powershell
pwsh -NoProfile -File ./x.ps1 test -p folio-cloud --release --test load -- --ignored --nocapture
```

Unos 1.000 clientes WebSocket (20 dispositivos por libreta), cada uno envía un lote sellado de ~1 KiB por segundo durante
20 s. Mide la memoria máxima del servidor, la latencia de reenvío (desde que un dispositivo envía hasta que el lote llega a
otro de la misma libreta) en p50 y p99, y lotes guardados y reenvíos por segundo. Se ajusta con `FOLIO_LOAD_CLIENTS`,
`FOLIO_LOAD_PER_NOTEBOOK`, `FOLIO_LOAD_EVERY_MS` y `FOLIO_LOAD_SECS`. En Linux y macOS, antes, `ulimit -n 8192`. Cliente y
servidor van en la misma máquina, así que los números son una cota de lo que aguanta, no una medición de producción.
