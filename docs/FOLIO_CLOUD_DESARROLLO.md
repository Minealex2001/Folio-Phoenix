# Folio Cloud: desarrollo (fases C2a a C3b)

Cómo arrancar el servidor de desarrollo, cómo correr las pruebas y dónde queda cada cosa. El plan está en
`docs/PLAN_FOLIO_CLOUD.md`; las cuentas y las claves (formatos, etiquetas, qué ve el servidor), en
`docs/FOLIO_CLOUD_CRIPTO.md`. Esto es solo la parte práctica. Todavía no hay interfaz: la app solo lo usa en compilaciones
de depuración y detrás de variables de entorno (al final).

## Las piezas

| Crate | Qué es | Depende de |
|---|---|---|
| `crates/cloud-proto` (`folio-cloud-proto`) | Protocolo y criptografía: mensajes, sellado, claves, relleno | nada de tokio ni de ficheros (sirve tal cual para web y móvil) |
| `crates/cloud-server` (`folio-cloud`, binario `folio-cloud`) | El servidor: tokio, axum, SQLite en WAL, blobs en disco | `folio-cloud-proto` |
| `crates/sync` (`folio-sync`) | El dispositivo: cuenta y claves (`account.rs`), llavero (`secrets.rs`), passkeys (`passkey/`), código entre equipos (`link.rs`), cola de salida, lotes, WebSocket, instantáneas, adjuntos | `folio-cloud-proto`, `folio-store`, `folio-secrets` |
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
- Las cuentas son las de verdad (código por correo, contraseña con OPAQUE, clave de cuenta; ver
  `docs/FOLIO_CLOUD_CRIPTO.md`). `--dev` solo cambia **cómo llega el código**: no se manda ningún correo y
  `GET /dev/last-code?email=<correo>` devuelve el último (JSON `{"code": "12345678"}`). Sin `--dev` esa ruta no existe y
  hace falta SMTP (`--smtp-host`, `--mail-from`, `--smtp-user`, `--smtp-password-file`, `--smtp-port`; sin probar contra un
  servidor real). Lo dice `--help` y lo avisa el registro al arrancar. Nunca `--dev` en un servidor público.
- Códigos: `--code-ttl-secs` (600), `--codes-per-email` (5 por hora), `--codes-per-ip` (30 por hora).
- La clave de configuración de OPAQUE y la de los códigos van en `<datos>/server-setup.key` (o `--setup-key`), fuera de la
  base de datos; se crea la primera vez. Una base de datos de C2 (esquema 1) no se migra: el servidor pide borrar la carpeta.
- Passkeys: con `--dev` valen para `http://localhost:<puerto>` (no para `127.0.0.1`: WebAuthn no admite IP). Fuera de `--dev`,
  `--public-url https://…` y, si hace falta, `--rp-id`; sin ellos el servidor no ofrece passkeys. Límites: `--passkey-ttl-secs`
  (300), `--passkeys-per-ip` (120 por hora) y `--link-ttl-secs` (300, código entre equipos).
- Una base de datos de C3a (esquema 2) se migra sola a la 3 (tabla `passkeys`).
- Solo `http://` y `ws://` todavía (TLS es C3d, detrás de Caddy).
- `--help` lista los límites: tamaño de lote, de instantánea y de adjunto, lotes por segundo y cuenta, cuota (de momento
  solo un tope fijo), cada cuántos lotes se pide una instantánea, retención y cada cuánto se compacta.
- `GET /status` (sin sesión) devuelve versión, conexiones abiertas y memoria del proceso (`rss_bytes`).

### Dónde quedan los datos

Todo dentro de `--data-dir` (usar siempre una carpeta temporal y borrarla al acabar):

- `folio-cloud.db`: SQLite en WAL. Cuentas (identidad pública, identidad privada sellada, lista de dispositivos firmada),
  códigos (solo su HMAC), ranuras, registros OPAQUE, dispositivos (con su clave pública), sesiones (solo el hash del token),
  libretas con su roster firmado, sobres de claves, lotes sellados, contadores por dispositivo, instantáneas y blobs (solo
  metadatos).
- `server-setup.key`: la clave de configuración de OPAQUE y la de los códigos (0600 en Unix).
- `blobs/snap/<libreta>/…` y `blobs/blob/<libreta>/<id>`: instantáneas y adjuntos sellados.
- `logs/`: registro (en inglés, ids y tamaños, nunca contenido).

En el dispositivo, `folio-sync` guarda:

- `<datos>/cloud/device.json`: id del dispositivo y el último contador usado (formato 2; la clave Ed25519 está en el
  llavero, `SecretKeyStore`).
- `<datos>/cloud/account.json`: servidor, correo, ids y la identidad pública de la cuenta (nada secreto).
- En el llavero del sistema (servicio = id de la app): clave del dispositivo, sesión, clave de cuenta y claves de miembro
  (`crates/sync/src/secrets.rs`). Con `FOLIO_TEST_NO_KEYRING=1`, en `<datos>/cloud/secrets.json` en su lugar: **solo para
  pruebas y desarrollo**.
- En la propia libreta (kv, nunca se sincroniza): `local.sync.notebook`, `local.sync.cursor`, `local.sync.counters`,
  `local.sync.outbox_acked`, `local.sync.blob.<hash>`, el dueño fijado (`local.sync.owner`) y las versiones de las listas
  de dispositivos vistas (`local.sync.devices.<cuenta>`).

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
- `folio-cloud-proto` (C3a): vectores de RFC 9180, 8032 y 5869; OPAQUE de ida y vuelta; ranuras, sobres, listas de
  dispositivos y rosters (firmas, pin, vuelta atrás, traspaso, roles por época) y `proptest` en cada analizador.
- `folio-sync`: dispositivo (fichero y llavero), secretos en fichero, formato de la clave de recuperación y el motor contra el
  relé en memoria (`MemoryHub`) con claves de verdad.
- `folio-cloud/tests/account.rs`: crear la cuenta y entrar en un segundo dispositivo; contraseña equivocada rechazada y
  bloqueada; entrar con la clave de recuperación y poner una contraseña nueva; códigos que caducan, se gastan y tienen
  límite; una lista de dispositivos falsificada por el servidor (editando su base de datos), rechazada al entrar y al unirse.
- `folio-cloud/tests/keys.rs`: quitar a un miembro abre una época nueva, el servidor rechaza sus lotes y, si guarda uno
  igualmente, los clientes lo rechazan mientras sus cambios de antes siguen valiendo para quien se une después; una libreta
  con contraseña propia abierta en otro dispositivo (con la contraseña y con su clave de recuperación); un roster
  manipulado por el servidor, rechazado.
- `folio-cloud/tests/passkeys.rs` (C3b): passkeys con un autenticador por software (`tests/soft/`, crates `passkey-*`), por la vía
  de la app y con las llamadas de la página: con y sin PRF, retos y códigos repetidos o caducados, PKCE y sesión equivocados,
  quitar, límites, y que ni la AK ni la salida PRF estén en ningún fichero del servidor (base de datos, WAL y registro).
- `folio-cloud/tests/links.rs` (C3b): código bueno, malo, agotado, caducado, repetido y cancelado por cada lado; otra cuenta; y un
  proxy que cambia cada mensaje.
- `folio-cloud/tests/page_browser.rs` (C3b, no corre sola): la página en un navegador de verdad, ver abajo.
- `folio-cloud/tests/dev_flow.rs`: lo que hace la app con `FOLIO_SYNC_DEV` (crear la cuenta, reutilizar la sesión, volver a
  entrar sin ella, contraseña que falta o equivocada, publicar, unirse y sincronizar).
- `folio-cloud/tests/sync.rs`: arranca el binario real con `--dev --listen 127.0.0.1:0` en una carpeta temporal y prueba
  con dos y tres dispositivos (cada uno, una libreta `folio-store` y su motor): ediciones a la vez de texto, bloques, una
  base de datos y un lienzo; un dispositivo sin conexión que sigue editando y vuelve; el conflicto «borrar contra editar»
  igual en los dos lados; un lector que recibe pero cuyo envío rechaza el servidor (y un lote firmado por otro
  dispositivo); un tercer dispositivo que entra con instantánea y lotes después de una compactación; un dispositivo que
  vuelve con un cursor anterior a lo compactado y toma la instantánea; un adjunto de ida y vuelta (y que el servidor lo
  guarda en un tramo de 64 KiB); reiniciar el motor y seguir desde el cursor.
- La CI corre estas pruebas en Windows, macOS y Linux (`tools/ci/scope.sh`, lista `pure`).

### La página en un navegador (no corre sola)

```powershell
$env:FOLIO_TEST_BROWSER = 'C:\Program Files\Google\Chrome\Application\chrome.exe'
pwsh -NoProfile -File ./x.ps1 test -p folio-cloud --test page_browser -- --ignored --nocapture
```

Chrome, Edge o Chromium sin ventana, con un perfil vacío en una carpeta temporal y un autenticador virtual del protocolo DevTools:
no toca el perfil ni las passkeys de nadie y no sale ningún diálogo. `FOLIO_TEST_SHOTS=<carpeta>` guarda capturas de la página.

### Probar una passkey de verdad (Windows Hello)

A mano, porque sale el diálogo del sistema. En una ventana de PowerShell, el servidor:

```powershell
pwsh -NoProfile -File ./x.ps1 run -p folio-cloud -- --dev --data-dir $env:TEMP\folio-passkey
```

En otra, el ejemplo:

```powershell
pwsh -NoProfile -File ./x.ps1 run -p folio-sync --example passkey -- http://127.0.0.1:8787          # diálogo de Windows
pwsh -NoProfile -File ./x.ps1 run -p folio-sync --example passkey -- http://127.0.0.1:8787 --page   # página en el navegador
```

Crea una cuenta inventada, le añade una passkey y entra con ella desde un segundo dispositivo. Tiene que acabar en «Signed in, and
the account is open.»; si dice «the keys stay closed (no PRF)», ese autenticador no da la PRF. `--check` solo dice si el sistema
tiene la vía nativa, sin abrir nada. Al acabar: Ctrl+C en el servidor, borrar `$env:TEMP\folio-passkey` y quitar la passkey de
`localhost` en Configuración › Cuentas, en el apartado de claves de acceso (passkeys).

### Prueba de carga (no corre sola)

```powershell
pwsh -NoProfile -File ./x.ps1 test -p folio-cloud --release --test load -- --ignored --nocapture
```

Unos 1.000 clientes WebSocket (20 dispositivos por libreta), cada uno envía un lote sellado de ~1 KiB por segundo durante
20 s. Mide la memoria máxima del servidor, la latencia de reenvío (desde que un dispositivo envía hasta que el lote llega a
otro de la misma libreta) en p50 y p99, y lotes guardados y reenvíos por segundo. Se ajusta con `FOLIO_LOAD_CLIENTS`,
`FOLIO_LOAD_PER_NOTEBOOK`, `FOLIO_LOAD_EVERY_MS` y `FOLIO_LOAD_SECS`. En Linux y macOS, antes, `ulimit -n 8192`. Cliente y
servidor van en la misma máquina, así que los números son una cota de lo que aguanta, no una medición de producción.

## Dos Folio sincronizando (desarrollo)

Dos ventanas de Folio en el mismo PC, cada una con su carpeta de datos y la misma cuenta (dos dispositivos de la misma
persona), mantienen una libreta igual a través de un `folio-cloud --dev` local, con la cuenta y las claves de verdad
(C3a). **Solo en compilaciones de depuración**: en una de publicación las variables no se leen. Sin interfaz (las
pantallas de entrar y el indicador de sincronización son C3c).

### Variables

| Variable | Qué hace |
|---|---|
| `FOLIO_SYNC_DEV=http://127.0.0.1:8787` | Lo enciende: la dirección del servidor de desarrollo. |
| `FOLIO_SYNC_EMAIL` | La cuenta (por defecto `dev@folio.test`). El mismo correo en las dos ventanas = una persona con dos dispositivos. |
| `FOLIO_SYNC_PASSWORD` | La contraseña de cifrado de la cuenta. **Obligatoria, sin valor por defecto**: sin ella la sincronización se queda apagada y el registro lo dice. La primera ventana crea la cuenta con ella; las demás entran con la misma. |
| `FOLIO_SYNC_JOIN=<id de libreta en la nube>` | Al arrancar, abre la libreta local unida a esa libreta de la nube; si no hay ninguna, la crea desde el servidor («Libreta sincronizada»). |
| `FOLIO_TEST_NO_KEYRING=1` | Opcional: guarda la clave de cuenta, la sesión y la clave del dispositivo en `<datos>/cloud/secrets.json` en vez del llavero del sistema (así no quedan entradas en el llavero al borrar la carpeta). |

`FOLIO_SYNC_SECRET` ya no existe (las claves de cada libreta son las de la cuenta, en sobres). El código lo lee la app del
servidor de desarrollo (`GET /dev/last-code`); con un servidor sin `--dev` no se puede entrar todavía (falta la pantalla).

### Qué hace la app (`crates/app/src/cloud_dev.rs`)

- La primera vez en una carpeta de datos: pide un código, lo lee del servidor y entra con la contraseña (o crea la cuenta
  si el correo no tiene ninguna). Las siguientes veces usa la sesión guardada; si el servidor ya no la conoce, vuelve a
  entrar.
- Al abrir una libreta (antes de abrir su lector y su escritor): si no está en la nube, la publica (sin contraseña propia)
  con un id nuevo, lo escribe en el registro (`sync: notebook published`) y en `<datos>/cloud/last-published.txt`.
- Con la libreta ya en la ventana, arranca un motor (`folio-sync`) con su propia conexión al almacén. Cerrar, cambiar de
  libreta o bloquearla lo para.
- Lo que llega de la otra ventana: recarga el árbol si cambió, y si cambió la página abierta la vuelve a abrir donde
  estaba, pero no mientras se escribe en ella: espera a que lleve un segundo quieta y el escritor haya guardado.

### Probarlo con dos ventanas

En PowerShell, desde la raíz de `Octavo`:

```powershell
pwsh -NoProfile -File ./x.ps1 build -p folio-app -p folio-cloud
$base = Join-Path $env:TEMP 'folio-sync-dev'
New-Item -ItemType Directory -Force "$base\server", "$base\a", "$base\b" | Out-Null

# 1. El servidor (escribe «listening on 127.0.0.1:8787»)
$srv = Start-Process .\target\debug\folio-cloud.exe -ArgumentList '--dev', '--data-dir', "$base\server" -PassThru

# 2. La contraseña de esta prueba: se pide, no se escribe en ningún fichero
$env:FOLIO_SYNC_PASSWORD = Read-Host 'Contraseña de cifrado para la prueba' -MaskInput
$env:FOLIO_SYNC_DEV = 'http://127.0.0.1:8787'
$env:FOLIO_TEST_NO_KEYRING = '1'

# 3. Ventana A: crea la cuenta y una libreta (FOLIO_AUTO_NOTEBOOK), y la publica
$env:FOLIO_AUTO_NOTEBOOK = '1'
$a = Start-Process .\target\debug\folio.exe -ArgumentList '--data-dir', "$base\a" -PassThru
# Unos segundos después:
$id = (Get-Content "$base\a\cloud\last-published.txt").Trim()

# 4. Ventana B: entra en la misma cuenta (mismo correo y contraseña) y se une a esa libreta
Remove-Item Env:FOLIO_AUTO_NOTEBOOK
$env:FOLIO_SYNC_JOIN = $id
$b = Start-Process .\target\debug\folio.exe -ArgumentList '--data-dir', "$base\b" -PassThru
Remove-Item Env:FOLIO_SYNC_JOIN, Env:FOLIO_SYNC_DEV, Env:FOLIO_SYNC_PASSWORD, Env:FOLIO_TEST_NO_KEYRING

# Al acabar: cerrar las dos ventanas y el servidor (solo estos PID) y borrar las carpetas
Stop-Process -Id $a.Id, $b.Id, $srv.Id
Remove-Item -Recurse -Force $base
```

Qué se espera: B abre «Libreta sincronizada» con las páginas de A. Escribir en una página de A aparece en B en
alrededor de un segundo (300 ms del escritor, 150 ms del motor, el servidor, 300 ms para juntar cambios en la otra
ventana); si B tiene esa página abierta y nadie escribe en ella, se recarga en su sitio. Crear, renombrar, mover o
mandar a la papelera una página se ve en el árbol de la otra. Lo mismo de B hacia A. Los registros de cada ventana
(`<datos>\logs`) dicen `sync: account created` (A) o `sync: device signed in` (B), `sync: engine started`,
`sync: batch pushed`, `crdt: changes imported` y `sync: remote changes shown`. Volver a abrir A o B sigue desde donde
estaba (cursor y sesión guardados). Sin `FOLIO_SYNC_PASSWORD` el registro dice
`sync: FOLIO_SYNC_DEV is set but FOLIO_SYNC_PASSWORD is not` y no sincroniza.

### Límites conocidos

- **Escribir a la vez en el mismo bloque.** El escritor guarda el texto entero del bloque; el almacén lo convierte en un
  diff contra lo que tiene. Si B escribe en un bloque mientras le llega un cambio de A en ese mismo bloque (B aún no ha
  recargado la página porque estaba escribiendo), al guardar B el texto que tiene en pantalla se borra lo que A había
  añadido en ese bloque. En bloques distintos de la misma página no pasa. Arreglo pendiente: aplicar los cambios remotos
  dentro del editor abierto en vez de recargar la página.
- Recargar la página quita el cursor de donde estaba (el desplazamiento se conserva).
- Sin indicador de estado ni de conflictos en pantalla; los conflictos se guardan como en C1 y C2a.
- La app solo publica libretas sin contraseña propia y solo entra con códigos de un servidor `--dev`.
- macOS y Linux: «solo compila» (el código no tiene nada propio de Windows, pero no se ha probado en ellos).

## Para la interfaz (C3c)

Todo en `folio-sync`, sin textos: los errores son `AccountError`.

- Entrar: `sign_in_code`, `sign_in_with_passkey` (vía nativa: `passkey::native()`, `None` si no hay) o `sign_in_in_browser`. Los de
  passkey dan `SignIn::Open(Account)` o `SignIn::Locked(SignedIn)`; con `SignedIn`: `unlock` (contraseña o clave de recuperación),
  `start_link` o `sign_out`.
- Passkeys: `Account::passkeys`, `add_passkey`, `add_passkey_in_browser`, `remove_passkey`. Antes de añadir o quitar,
  `confirm_password` (vale 10 minutos; si falta, `AccountError::ConfirmPassword`).
- Equipo nuevo: `SignedIn::start_link` → `LinkGuest::{wait_code, enter, cancel}`. Equipo con sesión: `SyncEvent::LinkRequested` o
  `Account::pending_links` → `show_link_code` → `LinkHost::{code, wait, cancel}`, o `refuse_link`.
- Avisos del motor: `SyncEvent::{LinkRequested, LinkEnded, PasskeysChanged}`; llegan también sin ninguna libreta sincronizada.
