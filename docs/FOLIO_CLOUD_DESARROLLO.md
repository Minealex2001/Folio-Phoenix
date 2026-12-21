# Folio Cloud: desarrollo (fases C2a y C2b)

Cómo arrancar el servidor de desarrollo, cómo correr las pruebas y dónde queda cada cosa. El plan está en
`docs/PLAN_FOLIO_CLOUD.md`; esto es solo la parte práctica. Todavía no hay interfaz: la app solo lo usa en compilaciones
de depuración y detrás de variables de entorno (C2b, al final).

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

Después de publicar o unirse, la libreta trabaja como el miembro de la cuenta (el miembro implícito `local` ya no existe
en su tabla). El primer roster lo apunta en `local.sync.member` (del dispositivo, nunca se sincroniza) y toda conexión
abierta con el miembro por defecto (`StoreOptions::default()`, lo que usa la app) trabaja ya como la cuenta. Una copia
restaurada pierde el enlace con la nube (`local.sync.notebook`, cursor, contadores…) pero conserva ese miembro, porque sin
él no se podría editar.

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

## C2b: dos Folio sincronizando

Dos ventanas de Folio en el mismo PC, cada una con su carpeta de datos y la misma cuenta de desarrollo (dos dispositivos
de la misma persona), mantienen una libreta igual a través de un `folio-cloud --dev` local. **Solo en compilaciones de
depuración**: en una de publicación las variables no se leen. Sin interfaz (el indicador de sincronización es C3).

### Variables

| Variable | Qué hace |
|---|---|
| `FOLIO_SYNC_DEV=http://127.0.0.1:8787` | Lo enciende: la dirección del servidor de desarrollo. |
| `FOLIO_SYNC_EMAIL` | La cuenta de desarrollo (por defecto `dev@folio.test`). El mismo correo en las dos ventanas = una persona con dos dispositivos. |
| `FOLIO_SYNC_SECRET` | La frase de la que salen las claves de cada libreta (por defecto `folio-dev`). Tiene que ser la misma en las dos. |
| `FOLIO_SYNC_JOIN=<id de libreta en la nube>` | Al arrancar, abre la libreta local unida a esa libreta de la nube; si no hay ninguna, la crea desde el servidor («Libreta sincronizada»). |

**Inseguro a propósito.** La clave de la libreta es SHA-256(`folio-dev-notebook-secret-v1\0` ‖ frase ‖ `\0` ‖ id de la
libreta), y el id viaja en claro: quien sepa la frase abre todas las libretas hechas así. Sustituye al reparto de claves
de C3 (sobres HPKE, OPAQUE, PRF de la passkey) y desaparece con él (`crates/sync/src/dev.rs`).

### Qué hace la app (`crates/app/src/cloud_dev.rs`)

- Al abrir una libreta (antes de abrir su lector y su escritor): si no está en la nube, la publica con un id nuevo, lo
  escribe en el registro (`sync: notebook published`) y en `<datos>/cloud/last-published.txt`.
- Con la libreta ya en la ventana, arranca un motor (`folio-sync`) con su propia conexión al almacén. Cerrar, cambiar de
  libreta o bloquearla lo para.
- Lo que llega de la otra ventana: recarga el árbol si cambió, y si cambió la página abierta la vuelve a abrir donde
  estaba, pero no mientras se escribe en ella: espera a que lleve un segundo quieta y el escritor haya guardado.
- La sesión se guarda en `<datos>/cloud/account.json` junto a `device.json`; si el servidor ya no la conoce (por
  ejemplo, otra carpeta de datos del servidor), entra otra vez.

### Probarlo con dos ventanas

En PowerShell, desde la raíz de `Octavo`:

```powershell
pwsh -NoProfile -File ./x.ps1 build -p folio-app -p folio-cloud
$base = Join-Path $env:TEMP 'folio-c2b'
New-Item -ItemType Directory -Force "$base\server", "$base\a", "$base\b" | Out-Null

# 1. El servidor (deja la ventana abierta; escribe «listening on 127.0.0.1:8787»)
$srv = Start-Process .\target\debug\folio-cloud.exe -ArgumentList '--dev', '--data-dir', "$base\server" -PassThru

# 2. Ventana A: crea una libreta (FOLIO_AUTO_NOTEBOOK) y la publica
$env:FOLIO_SYNC_DEV = 'http://127.0.0.1:8787'
$env:FOLIO_AUTO_NOTEBOOK = '1'
$a = Start-Process .\target\debug\folio.exe -ArgumentList '--data-dir', "$base\a" -PassThru
# Unos segundos después:
$id = (Get-Content "$base\a\cloud\last-published.txt").Trim()

# 3. Ventana B: se une a esa libreta
Remove-Item Env:FOLIO_AUTO_NOTEBOOK
$env:FOLIO_SYNC_JOIN = $id
$b = Start-Process .\target\debug\folio.exe -ArgumentList '--data-dir', "$base\b" -PassThru
Remove-Item Env:FOLIO_SYNC_JOIN, Env:FOLIO_SYNC_DEV

# Al acabar: cerrar las dos ventanas y el servidor (solo estos PID) y borrar las carpetas
Stop-Process -Id $srv.Id
Remove-Item -Recurse -Force $base
```

Qué se espera: B abre «Libreta sincronizada» con las páginas de A. Escribir en una página de A aparece en B en
alrededor de un segundo (300 ms del escritor, 150 ms del motor, el servidor, 300 ms para juntar cambios en la otra
ventana); si B tiene esa página abierta y nadie escribe en ella, se recarga en su sitio. Crear, renombrar, mover o
mandar a la papelera una página se ve en el árbol de la otra. Lo mismo de B hacia A. Los registros de cada ventana
(`<datos>\logs`) dicen `sync: engine started`, `sync: batch pushed`, `crdt: changes imported` y
`sync: remote changes shown`. Volver a abrir A o B sigue desde donde estaba (cursor y sesión guardados).

### Límites conocidos

- **Escribir a la vez en el mismo bloque.** El escritor guarda el texto entero del bloque; el almacén lo convierte en un
  diff contra lo que tiene. Si B escribe en un bloque mientras le llega un cambio de A en ese mismo bloque (B aún no ha
  recargado la página porque estaba escribiendo), al guardar B el texto que tiene en pantalla se borra lo que A había
  añadido en ese bloque. En bloques distintos de la misma página no pasa. Arreglo en C3: aplicar los cambios remotos
  dentro del editor abierto en vez de recargar la página.
- Recargar la página quita el cursor de donde estaba (el desplazamiento se conserva).
- Sin indicador de estado ni de conflictos en pantalla (C3); los conflictos se guardan como en C1 y C2a.
- Las claves salen de una frase compartida (ver arriba): solo para probar en local.
- macOS y Linux: «solo compila» (el código no tiene nada propio de Windows, pero no se ha probado en ellos).
