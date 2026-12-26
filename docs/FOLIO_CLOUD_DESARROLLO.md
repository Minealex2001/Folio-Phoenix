# Folio Cloud: desarrollo (fases C2a a C3d)

Cómo arrancar el servidor de desarrollo, cómo correr las pruebas y dónde queda cada cosa. El plan está en
`docs/PLAN_FOLIO_CLOUD.md`; las cuentas y las claves (formatos, etiquetas, qué ve el servidor), en
`docs/FOLIO_CLOUD_CRIPTO.md`. Esto es solo la parte práctica. Cómo probarlo con dos ventanas de Folio, al
final.

## Las piezas

| Crate | Qué es | Depende de |
|---|---|---|
| `crates/cloud-proto` (`folio-cloud-proto`) | Protocolo y criptografía: mensajes, sellado, claves, relleno | nada de tokio ni de ficheros (sirve tal cual para web y móvil) |
| `crates/cloud-server` (`folio-cloud`, binario `folio-cloud`) | El servidor: tokio, axum, SQLite en WAL, blobs en disco | `folio-cloud-proto` |
| `crates/sync` (`folio-sync`) | El dispositivo: cuenta y claves (`account.rs`), llavero (`secrets.rs`), passkeys (`passkey/`), código entre equipos (`link.rs`), cola de salida, lotes, WebSocket, instantáneas, adjuntos | `folio-cloud-proto`, `folio-store`, `folio-secrets` |
| `crates/store/src/crdt/sync.rs` | Lo que el motor le pide al almacén (cola, instantánea, miembros, adjuntos) | |

La frontera de portabilidad es `folio-cloud-proto`: todo lo que necesitan web y móvil para hablar con el servidor y abrir
lo que baja. `folio-sync` es el dispositivo entero, en un equipo y en un navegador (`rt.rs` y `transport/` tienen las dos versiones).

## Arrancar el servidor de desarrollo

Desde la raíz de `Octavo`, en PowerShell (como todo lo demás, con `./x.ps1`):

```powershell
pwsh -NoProfile -File ./x.ps1 run -p folio-cloud -- --dev --data-dir $env:TEMP\folio-cloud-dev
```

- Escucha en `127.0.0.1:23650` (`--listen 127.0.0.1:0` elige un puerto libre). Cuando está listo escribe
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
- El servidor habla `http://`; el TLS lo pone un proxy delante (Caddy). La app habla `https://` y `wss://` con los certificados en los
  que confía el sistema, y `http://` solo con este mismo equipo. Con proxy, `--trusted-proxy` (sus direcciones, o `private`): sin eso
  los límites por dirección contarían a todo el mundo como uno.
- El panel de administración va en otro puerto (`127.0.0.1:23651`; con `--dev`, solo si se da `--admin-listen`): `docs/FOLIO_CLOUD_PANEL.md`.
  Con `--dev` cualquiera se registra; sin él, solo quien tiene invitación.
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
- `folio-sync/tests/reliability.rs`: el motor cuando algo falla, con un transporte que corta, rechaza o se cuelga: adjuntos
  pendientes tras reiniciar o publicar, un cambio de más de 10 MB (va en partes), una libreta que falla sin parar a la otra,
  soltar una libreta con una llamada a medias, una apertura vieja que termina tarde, transferencias y WebSocket parados,
  y que la grabación de una reunión no sale del equipo si no se pide (`Store::sync_meeting_audio`).
- `folio-cloud/tests/account.rs`: crear la cuenta y entrar en un segundo dispositivo; contraseña equivocada rechazada y
  bloqueada; entrar con la clave de recuperación y poner una contraseña nueva; códigos que caducan, se gastan y tienen
  límite; una lista de dispositivos falsificada por el servidor (editando su base de datos), rechazada al entrar y al unirse.
- `folio-cloud/tests/proof.rs`: un equipo robado y quitado, con el correo de su dueño, no abre nada; todas las rutas con una sesión
  solo de código; intentos de la clave de recuperación; contraseña nueva desde cada forma de entrar.
- `folio-cloud/tests/own.rs` (C3d): cambiar el correo, descargar los datos, borrar la cuenta y conservarla, y los avisos por correo. Con
  `--dev`, `GET /dev/mails?email=` da los correos de imitación desde que arrancó el servidor.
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
- `folio-cloud/tests/dev_flow.rs`: dos carpetas de datos con la misma cuenta (crearla, reutilizar la sesión, volver a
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
pwsh -NoProfile -File ./x.ps1 run -p folio-sync --example passkey -- http://127.0.0.1:23650          # diálogo de Windows
pwsh -NoProfile -File ./x.ps1 run -p folio-sync --example passkey -- http://127.0.0.1:23650 --page   # página en el navegador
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

## Dos Folio sincronizando

Dos ventanas en el mismo PC, cada una con su carpeta de datos y la misma cuenta (dos dispositivos de la misma persona),
con un `folio-cloud --dev` local. Todo se hace con la interfaz; las variables `FOLIO_SYNC_*` y `cloud_dev.rs` ya no existen.

### Qué servidor usa la app

`https://api.folio.com.es`, salvo que se elija otro en Ajustes › Folio Cloud › Servidor (solo sin sesión). Se guarda en
`<datos>/cloud/server.json` al pulsar «Probar» y contestar: `{"kind":"folio"}` o `{"kind":"own","base":"http://127.0.0.1:23650"}`.
Sin `https://` solo vale este mismo equipo. En las pruebas se puede escribir ese fichero antes de abrir Folio.

### Preparar

En PowerShell, desde la raíz de `Octavo`:

```powershell
pwsh -NoProfile -File ./x.ps1 build -p folio-app -p folio-cloud
$base = Join-Path $env:TEMP 'folio-cloud-prueba'
New-Item -ItemType Directory -Force "$base\server", "$base\a\cloud", "$base\b\cloud" | Out-Null
'{"kind":"own","base":"http://127.0.0.1:23650"}' | Set-Content "$base\a\cloud\server.json", "$base\b\cloud\server.json"
$env:FOLIO_TEST_NO_KEYRING = '1'      # las claves, en <datos>\cloud\secrets.json y no en el llavero
$env:FOLIO_BACKUP_DIR = "$base\copias"

$srv = Start-Process .\target\debug\folio-cloud.exe -ArgumentList '--dev', '--data-dir', "$base\server" -PassThru
$a = Start-Process .\target\debug\folio.exe -ArgumentList '--data-dir', "$base\a" -PassThru
$b = Start-Process .\target\debug\folio.exe -ArgumentList '--data-dir', "$base\b" -PassThru
```

### Recorrido

1. **A:** crear una libreta. Ajustes › Folio Cloud › «Crear cuenta…» con un correo inventado. El código no se manda; se pide con
   `(Invoke-RestMethod 'http://127.0.0.1:23650/dev/last-code?email=<correo>').code`.
2. **A:** Ajustes › Libreta y seguridad › «Sincronizar esta libreta». Si está cifrada pide su contraseña y enseña una clave de
   recuperación para Folio Cloud. Abajo, junto a «Guardado», pone «Sincronizado».
3. **B:** Ajustes › Folio Cloud › «Entrar…» con el mismo correo. Después, menú de libretas › «En Folio Cloud…» › «Añadir» › «Abrir».
4. Escribir en una y mirar la otra: tarda alrededor de un segundo. Si la página está abierta y nadie escribe en ella, se
   recarga en su sitio.
5. Parar el servidor: «Sin conexión» en las dos. Escribir, volver a arrancarlo y ver que se juntan.

Al acabar: `Stop-Process -Id $a.Id, $b.Id, $srv.Id` y `Remove-Item -Recurse -Force $base`.

### Una carpeta con la sesión ya abierta

Para capturas y pruebas sin pasar por los diálogos (con `FOLIO_TEST_NO_KEYRING=1` también al abrir Folio):

```powershell
pwsh -NoProfile -File ./x.ps1 run -p folio-sync --example signed_in -- http://127.0.0.1:23650 "$base\a" ana@example.test "$base\clave.txt" "PC de Ana"
```

Crea la cuenta si no existe. La contraseña se lee del fichero; si no está, genera una y la escribe ahí. Con el mismo fichero y
otra carpeta, entra como segundo dispositivo.

### Otra persona que comparte una libreta

`--example friend -- <servidor> marta@example.test ana@example.test editor|reader`: crea la cuenta de Marta, comparte «Viaje» con Ana y obedece lo que
se le escribe: `say <texto>` (chat), `comment <palabras>|<texto>`, `answer <texto>`, `done` (resuelve) y `see` (enseña lo que ve ella). Ana la acepta en Folio.

### Dónde está en la app (`crates/app/src/cloud/`)

- `mod.rs`: la cuenta, el motor y la libreta abierta. `live.rs`: los cambios de otros equipos en la ventana.
- `notebooks.rs`: subir, dejar de sincronizar y traer una libreta. Lo que baja se monta en `<datos>/cloud/joining` y solo pasa
  a `notebooks` cuando está entero; lo que quede ahí se borra al arrancar.
- `<libreta>/cloud.json` repite el id de la nube, para saber qué libretas están aquí sin abrirlas (una cifrada y bloqueada no
  se puede leer). Va con la carpeta a la papelera; una copia de seguridad no lo lleva. Si la libreta está en la papelera,
  «Añadir» la recupera en vez de bajar otra.
- `settings_ui.rs`, `status_ui.rs`, `notebooks_dialog.rs`, `sync_dialog.rs`: Ajustes, barra de estado, «En Folio Cloud» y los
  diálogos de una libreta. `account_dialog.rs`: crear la cuenta y entrar.
- `others.rs`: las que están aquí y no están abiertas. Cada minuto se repasa la lista (y a los 5 s de abrir la cuenta) y el motor
  recibe las que Folio puede leer solo: sin contraseña o desbloqueadas; una por libreta de la nube.
  - Quien necesite el fichero para él solo llama antes a `Cloud::reserve`; la que estaba abierta queda reservada desde
    `Cloud::release` hasta que se abre otra. En Windows, mover la carpeta con el fichero abierto falla.
  - Lo que llega para ellas no pasa a la ventana (`Cloud::of_another`). Si llegó mientras se abría, la ventana lo lee otra vez.
  - `Engine::set_open` dice cuál está abierta. En las demás, lo que hay que enviar se mira cada 2 s y no 10 veces por segundo;
    lo que llega entra al momento. Con seis libretas en reposo, el motor pasó del 2 % al 0,6 % de un núcleo.
  - Visto en la app (Linux, seis libretas y un servidor local): una página creada en otro equipo está al abrir la libreta con el
    servidor ya parado, y borrar una libreta mueve su carpeta sin que nadie la vuelva a abrir.
  - Prueba: `the_notebooks_that_are_not_open_are_synced_too` (`crates/sync/tests/reliability.rs`).
- `boxes.rs`: «Sincronizar con la libreta bloqueada». El buzón es `folio_sync::mailbox`, en `<libreta>/cloud-box/`:
  - `Cloud::box_up` lo deja al bloquear (después de cerrar la libreta y antes de `keys::forget`) y al salir. No espera a la red;
    sella hasta 64 MB o 1,5 s y lo que no quepa sale al desbloquear. En la prueba tardó 9 ms.
  - Cada minuto, `Account::box_round` envía lo sellado (por la conexión del motor, `Engine::post`) y guarda lo que llega, hasta
    512 MB. No abre el fichero de la libreta ni usa sus claves. Lo que el servidor rechace se queda para el desbloqueo.
  - `Account::attach_boxed` lo vacía al volver a tener la libreta: quita del outbox lo que salió y aplica lo que llegó con las
    comprobaciones de siempre. Un lote de un equipo que el roster guardado no conoce se deja para el motor, que puede preguntar.
  - Perderlo no pierde nada: todo está también en el servidor o en la libreta. Un buzón dañado, a medias o de otro equipo o
    cuenta se tira. Apagar el ajuste o cerrar sesión los borra. No va en las copias de seguridad.
  - Pruebas: las cinco de «the mailbox of a locked notebook» en `crates/sync/tests/reliability.rs`. Visto en la app (Linux, una
    libreta cifrada y un servidor local): lo escrito sin conexión y bloqueado llega al otro equipo, y lo del otro equipo está al
    desbloquear con el servidor parado, tras reiniciar Folio.
- `password.rs`: la contraseña de la libreta, igual aquí y en la nube.
  - Lo que falta se apunta en `cloud.json` (`"password"`: `put`, `reseal`, `change` o `remove`) antes de cambiar el fichero de la
    libreta. Si al final la libreta no quedó así, se tira.
  - Se hace al entregar la libreta al motor, antes de que la tenga (`settle`, en `start_hold`). La contraseña está solo en memoria
    (`Typed`) y se olvida al terminar, al bloquear o al cambiar de libreta; después solo vale volver a escribirla. El desbloqueo rápido no
    la da, así que en ese caso sigue pendiente y el panel de la barra de estado lo dice.
  - Una clave de recuperación creada sin conexión espera solo en memoria: si se bloquea o se cierra antes de que vuelva la red, abre la
    libreta en ese equipo pero no en la nube, y hay que generar otra.
  - Sin red se reintenta al volver. Si a este equipo le falta la contraseña y se quita en otro, lo mira cada minuto y sigue solo.
  - Pruebas: `crates/cloud-server/tests/notebook_password.rs` y las de `password.rs`. Visto en la app (Linux, dos equipos y un servidor
    local): ponerla, cambiarla sin conexión con la libreta abierta y ya bloqueada, quitarla sin conexión, crear la clave de
    recuperación y abrir con ella, y que otro equipo la ponga y la quite. Sin ver en la app: unirse desde un equipo nuevo con la
    clave y adjuntos vueltos a cifrar (los dos, en las pruebas).
  - Corregido de paso en el motor: una imagen añadida mientras se subían otras no salía hasta el siguiente cambio (`swept_seq`).
  - Visto de paso, de antes: al cerrar Ajustes nada tiene el teclado hasta hacer clic, y Ctrl+L no responde.

### Límites conocidos

- Escribir a la vez en el mismo bloque funciona desde el 2026-12-22: los cambios de fuera entran en el editor abierto sin
  recargar la página, y cada cursor se queda en su sitio (probado con dos ventanas).
- Linux: probado con dos ventanas bajo Xvfb. macOS: sin probar.

## Los diálogos de cuenta (C3c)

`crates/app/src/cloud/account_dialog/`. Para abrirlos sin pasar por Ajustes, solo en depuración:

- `FOLIO_START_CLOUD=create|signin|confirm|password|key|passkey`: abre ese diálogo al arrancar; con comas, uno detrás de
  otro (`signin,password`). El servidor se elige con `<datos>/cloud/server.json`
  (`{"kind":"own","base":"http://127.0.0.1:8801"}`).
- `FOLIO_TEST_PASSKEY_PAGE=<fichero>`: la dirección de la página de la passkey se escribe ahí y no se abre ni el navegador
  ni Windows Hello. La prueba `play_page` de `folio-cloud` (no corre sola) hace de navegador con una passkey de software:
  misma variable, y `FOLIO_TEST_PASSKEY_PRF=no` para una que no abre las claves. Termina al crear `page.stop` al lado.
- «Confirma tu contraseña» no sale tras crear la cuenta ni tras escribir la contraseña (vale diez minutos): entrar con la
  passkey y añadir otra (`FOLIO_START_CLOUD=signin,passkey`).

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

## Por dónde va (2026-12-22)

### C3e: calendarios propios y ajustes de la libreta

- `crates/store/src/crdt/rec.rs`: documentos `cal` y `prefs`, una entrada por campo. Lo siguiente (memoria y chats de Quill) usa
  lo mismo: un tipo nuevo es una marca en `crdt_dirty_recs` (con sus disparadores), leer su fila y escribirla.
- Migración 14: esas marcas, y volver a leer la historia del servidor desde el principio (la versión anterior rechazaba estos
  documentos). Un documento de un tipo que no se conoce ya no se rechaza: se guarda y se reenvía tal cual.
- Una app anterior a esta puede subir una instantánea sin estos documentos: actualizar todos los equipos de prueba a la vez.
- `SyncEvent::Applied` dice si cambiaron los calendarios o los ajustes; la app vuelve a leer solo eso.
- Pruebas: `crdt::rec` en `folio-store` y `calendars_and_settings` en `crates/cloud-server/tests/sync.rs`. En la app, con
  `FOLIO_TEST_REMOTE` y `crdt_peer … event:<id>:<título>` / `unevent:<id>`. **Dar a `crdt_peer` una copia de la libreta
  (`notebook.db` y su `-wal`), nunca el fichero que la app tiene abierto**: al cerrarlo, SQLite retira el `-wal` y la app deja de leerlo.

### C3e: memoria y conversaciones de Quill

- `crates/store/src/crdt/own.rs`: documentos `q:<cuenta>:m` (memoria) y `q:<cuenta>:<conversación>`, con cada valor cifrado para su
  dueño (`docs/FOLIO_CLOUD_CRIPTO.md`). Un mensaje es una sola entrada y viaja cuando la respuesta termina.
- La clave la tiene solo el acceso del motor (`EngineConfig::own`, `Store::sync_own`). Los demás accesos dejan marcas en
  `crdt_dirty_own` y el motor las convierte en cambios. Sin clave, el documento se guarda y se reenvía sin leerlo.
- Migración 15: `uid` en mensajes y recuerdos (su `id` es de cada equipo) y `pos` en los mensajes, que decide su orden; `seq` se
  vuelve a numerar. No guardar nunca un `id` de mensaje o de recuerdo en algo que viaje.
- No viajan los vectores ni `quill_changes` (deshacer).
- Pruebas: `crdt::own` en `folio-store` y `quill_is_each_persons_own` en `crates/cloud-server/tests/sync.rs`. En la app,
  `FOLIO_TEST_REMOTE` con `FOLIO_TEST_REMOTE_OWN=1` y `crdt_peer … ask:<título>:<pregunta>:<respuesta>`, `unchat:<título>` y
  `memory:<texto>`.

### C3e: suscripciones, cuentas de calendario y voces

- `crates/store/src/crdt/own/things.rs`: documentos `q:<cuenta>:c` (`account`, `source`) y `q:<cuenta>:v` (`voice`, `speaker`), con el
  mismo cifrado. Lo borrado puede volver («Deshacer», una reunión procesada otra vez).
- Migración 16: `uid` en `voices` (su `id` es de cada equipo; en lo que viaje, `uid`) y marcas en las cuatro tablas. Lo que cuenta cómo
  fue la última descarga no deja marca.
- `config.secret` de una cuenta (dónde guarda este equipo su clave) se quita al salir y se conserva al llegar. Una cuenta que
  llega queda en «Vuelve a iniciar sesión», y al hacerlo se elige el sitio de su clave en este equipo (`update_secret`).
- El proveedor `system` no viaja. Al borrarse una cuenta en otro equipo, `SyncEvent::Applied::accounts_gone` dice qué clave olvidar.
- Pruebas: `crdt::own::things` y `accounts_and_voices_are_each_persons_own`. En la app, `crdt_peer … subscribe:<nombre>:<dirección>`,
  `unsubscribe:<nombre>`, `account:<id>:<correo>` y `voice:<bloque de la reunión>:<nombre>`.

### C3e: audio de las reuniones y ficheros grandes

- El interruptor es `meetingAudio` de kv `settings.notebook` (`folio_store::KEY_MEETING_AUDIO`), de cada persona, y viaja como los demás.
  El motor lo mira en cada repaso y, si cambia, vuelve a buscar qué subir y qué bajar.
- Un adjunto mayor que `EngineConfig::part_bytes` (32 MB) va en trozos, con servidores de `MINOR_PARTS` (8). Se suben primero los
  trozos y al final el objeto que dice cuántos son. Por dónde iba queda en `local.sync.parts.<hash>`; al bajar, los trozos esperan
  en `.tmp` de los adjuntos, cifrados si la libreta lo está (`Store::sync_put_part`, `sync_join_parts`). El servidor conserva los
  trozos mientras se use el adjunto.
- Lo que falta en el servidor se vuelve a pedir cada vez más espaciado, hasta 60 repasos (2 minutos).
- La limpieza de adjuntos (`gc_attachments_at`) conserva también los que muestra un bloque: los llegados de otro equipo no tienen
  fila en `attachment_refs`, y se borraban a los 7 días.
- Un envío con varios cambios de la misma página deja solo lo último: antes, un bloque creado y borrado en el mismo envío seguía a
  la vista en el otro equipo.
- Pruebas: `recordings_go_when_asked_and_in_parts` y `a_big_attachment_goes_on_after_a_restart` (`crates/cloud-server/tests/sync.rs`);
  `an_attachment_in_parts`, `the_cleanup_keeps_what_another_device_sent` y `a_batch_with_a_block_made_and_deleted` (`crdt/sync.rs`).
  En la app: `crdt_peer … meeting:<id>:<wav>` y, después, el mismo WAV copiado en la carpeta de `FOLIO_TEST_REMOTE`.

### C3e: índice de Quill

- `crates/store/src/quill_share.rs` (tabla `quill_shared`, migración 17) dice qué páginas pedir y cuáles subir; el motor lo lleva en
  `Nb::quill_index` (`crates/sync/src/engine.rs`), con `index_every` y `index_quiet`.
- Mientras se pregunta, el indexador no calcula esas páginas (`quill_meta`, `sync_hold`: caduca solo a los 2 minutos).
- Prueba contra el servidor: `quills_index_is_made_once` (`crates/cloud-server/tests/sync.rs`), con vectores inventados. Falta verlo en la
  app con el modelo de verdad.
- Un byte por número, medido con EmbeddingGemma 2 (160 trozos de estos documentos, 60 búsquedas, CPU de 4 núcleos): el mismo primer
  resultado en 59 de 60 y 98 % de coincidencia en los cinco primeros. Calcular un trozo tarda unos 260 ms ahí.

### C3d: entrar con Folio en la web

La web (minealexgames.com) es **otro repositorio**; aquí está solo el servidor. Contrato para quien la hace: `docs/FOLIO_CLOUD_WEB.md`.

- Código en `crates/cloud-server/src/oauth/`: `mod.rs` (la página, sus llamadas y los códigos de un uso), `token.rs` (lo que llama el
  servidor de la web) y `db.rs` (esquema 9: `web_clients`, `web_sessions`). Página en `src/web/oauth.*`; `src/web/passkey.js` es común
  con la de passkeys de la app.
- Dar acceso a una web (también vale con el servidor en marcha; el secreto se ve una vez):

  ```powershell
  folio-cloud admin web add minealexgames https://minealexgames.com/api/folio/auth/callback http://localhost:3000/api/folio/auth/callback --data-dir <carpeta>
  ```

  `admin web` las lista y `admin web remove <nombre>` quita una y cierra sus sesiones. Repetir `add` con el mismo nombre cambia las
  direcciones y el secreto.
- Un token de la web no es una sesión: solo abre las rutas marcadas `Access::Website`. Al revés, tampoco. Lo comprueba
  `a_token_of_the_website_opens_nothing_else` con toda la tabla `ROUTES`.
- El código del correo vale solo en la página que lo pidió: no sirve en la app, ni el de la app aquí.
- Los tokens no se guardan: salen del secreto del servidor (`server-setup.key`), igual que la clave que firma el `id_token` (ES256).
  Cambiar ese fichero cierra las sesiones de la web.
- Suspender o borrar una cuenta, o cerrar todas sus sesiones desde el panel, la saca también de la web.
- Pruebas: `tests/web.rs`, y la página en un navegador real en `tests/page_browser.rs` (con `--ignored`).

### C3d: métricas, terminal y carga

- `--metrics-listen <dirección>` sirve `GET /metrics` (Prometheus) aparte, apagado por defecto: conexiones, cuentas, libretas, bytes,
  lotes, memoria y errores. Sin identificadores ni correos. No abrirlo a internet: no pide nada para entrar.
- `folio-cloud admin stats` y `admin account show|limit|suspend|resume|delete|keep <correo>`, para cuando no hay panel. Van junto al
  servidor en marcha y quedan en el registro del panel. Suspender o borrar desde la terminal no corta las conexiones ya abiertas
  hasta que se reinicia el servidor (el panel sí las corta).
- La CI de Linux corre `tests/load.rs` con 200 equipos durante 10 s (`FOLIO_LOAD_MAX_MIB=250`). Aquí: 52 MiB, p50 1,4 ms, p99 37 ms
  (compilación de desarrollo).

### C3d: pruebas con datos aleatorios

- `crates/cloud-proto/tests/fuzz.rs` (lotes y tramas alterados), `crates/cloud-server/tests/fuzz.rs` (todas las rutas, sacadas de
  `http.rs`, y el socket: nunca un 5xx ni nada guardado) y `crates/store/tests/crdt_fuzz.rs` (documentos dañados con la suma
  correcta, y cambios bien formados sin sentido). `FOLIO_FUZZ_CASES` cambia cuántos casos se prueban.
- Lo que llega de otro equipo no se da por bueno aunque venga firmado: `import_checked` (`crates/store/src/crdt/remote.rs`) lo
  importa, saca la instantánea y la vuelve a leer antes de guardarla. Si algo falla, se rechaza ese documento y el lote sigue.
  Cuesta unos 75 ms más en una página de 5.000 bloques (de 180 a 255 ms).

### C3d: adjuntos sin uso

- Una vez al día (`EngineConfig::used_every`), un equipo al día y con permiso de escritura manda los identificadores de los adjuntos
  que la libreta usa (`Store::sync_attachments_used`: bloques, páginas, papelera, grabaciones y referencias). El servidor no acepta la
  lista si al equipo le falta algún lote. Marca los demás con `blobs.unused_since` (esquema 8) y los borra a los 30 días
  (`--unused-secs`); cualquier lista que los incluya les quita la marca.
- La respuesta dice cuáles faltan en el servidor: el equipo que los tenga los sube de nuevo. Solo con servidores de `MINOR_USED` (6).
- Prueba: `unused_attachments_go_and_come_back` en `crates/cloud-server/tests/sync.rs`.

### C3d: servidores separados y versiones

- El servidor de Folio depende de la edición (`cloud::folio_server`): `api.folio.com.es` para Beta y Estable, `cloud-dev.folio.com.es`
  para la Nightly y las de desarrollo. `other_builds` impide poner a mano el de la otra edición como «Propio».
- **Versión mayor del protocolo.** Quien recibe algo de otra versión mayor lo sabe por el primer byte. El servidor contesta 426 con
  `ApiError::proto_major` por HTTP y `UnsupportedVersion` por el WebSocket; la app lo convierte en `AccountError` / `SyncProblem`
  `AppTooOld` o `ServerTooOld`. `GET /status` y ese campo no pueden cambiar nunca de forma: son lo que entiende una app antigua.

### C3d: Folio Cloud en el primer uso

`onboarding/cloud.rs` (paso `Step::Cloud`), `Part::Cloud` en la escena y la opción «Folio Cloud» de `import_body`.

- El diálogo de cuenta se abre encima del flujo (`open_cloud_account_in_flow`) y al acabar solo se cierra.
- La libreta no se sube en el paso, sino al terminar, ya abierta: `OnboardingEvent::Sync` → `CloudUi::sync_when_open` →
  `cloud_sync_wanted`. Sin cifrar, sola; cifrada, pide su contraseña y enseña la clave. Si Folio se cierra a mitad del flujo, lo
  recuerda la marca del primer uso (`cloud`).
- Si ya había cuenta al llegar (por ejemplo, la libreta se trajo de Folio Cloud), el paso no sale.
- Visto en la app (Linux, dos equipos, dos primeros usos seguidos): crear la cuenta desde el paso con una libreta cifrada hasta
  «Sincronizado», y traerla en el otro equipo con «Traer lo que ya tengo»; una libreta sin cifrar con «Ya tengo cuenta»; y repetir la
  bienvenida desde Ajustes. Sin ver: cerrar Folio a mitad del flujo, cancelar el diálogo de cuenta, tema oscuro, inglés, «Reducir
  movimiento», Windows y macOS.

### C3d: «Tus datos» y el espacio

En `crates/app/src/cloud/`: `account_dialog/yours.rs` (cambiar el correo y borrar la cuenta), `export.rs` y `export_dialog.rs`
(descargar los datos), `Step::Going` en `account_dialog/dialog.rs` (volver a entrar en una cuenta que se borra) y `OpenState::Full`
(sin espacio). Lo que se recuerda en el equipo está en `<datos>/cloud/notes.json`.

- Al borrar la cuenta el servidor cierra la sesión **antes** de contestar: por eso lo hace `Cloud::delete_account`, que no lo toma
  por «Sesión terminada», y no el diálogo.
- La descarga pone al día cada libreta antes de copiarla; las que no están en el equipo se bajan aparte y se borran al acabar. Una
  con contraseña propia que no esté aquí no se puede descargar.
- Visto en la app (Linux, dos ventanas): los dos diálogos con sus errores, descargar una libreta que no está en el equipo con un
  adjunto, borrar, conservar y volver a borrar, y el espacio casi lleno y lleno. Sin ver: cancelar a medias, una libreta cifrada,
  passkey en una cuenta que se borra, el aviso de libretas compartidas, tema oscuro, inglés y «Reducir movimiento».
- `FOLIO_START_CLOUD` admite además `email`, `delete` y `export`; la carpeta de la descarga, con `FOLIO_TEST_PICK_FOLDER`.

### C3c

La C3c está cerrada (2026-12-22): probada en Linux (Xvfb, dos ventanas) y con la CI en verde en Windows, macOS y Linux.

Último repaso (2026-12-22):

- **Adjuntos dentro de un bloque** (una imagen en unas columnas, los ficheros de una base de datos): ya se sincronizan. La
  grabación de una reunión metida en otro bloque tampoco sale del equipo.
- **Quien solo lee** descarga también los adjuntos.
- **Cambiar un texto muy largo**: buscar los cambios mínimos tiene un límite de tiempo (`crdt/text.rs`, `update`); pasado, se
  comparan líneas y, si tampoco, se sustituye el tramo distinto. Antes, 500 KB por un texto corto tardaban 86 s.
- **Reunión en un equipo sin su audio**: «El audio está en el equipo donde se grabó», sin recortar, exportar ni borrar el audio.
- **Borrado automático del audio** (por días o «Al resumir»): solo actúa el equipo que tiene la grabación. Antes, otro equipo
  sin ella podía quitársela al que la guardaba.
- **Ficheros que llegan después de su bloque**: imágenes, tarjetas de archivo, Drive y bases de datos se quedaban en «No se encuentra»
  hasta reiniciar. El motor avisa (`SyncEvent::Attachments`) y las vistas vuelven a mirar (`attach::Arrivals`).
- **«1 conflicto»** se quedaba en la barra de estado después de resolverlo en ese mismo equipo.
- En una libreta sincronizada, Reuniones ya no dice que todo se queda en este equipo, y el aviso al grabar dice que la
  transcripción se sincroniza.

Visto en la app con dos ventanas: subir y añadir una libreta, escribir en vivo, dos valores distintos y «este equipo» en un
conflicto, desvincular y volver a publicar, borrar una libreta de la nube (el otro equipo conserva su copia y lo dice), quitar
un equipo («Sesión terminada»; lo que escribe ya no sale), una reunión simulada vista desde el otro equipo,
y un fichero de Drive, una imagen y un archivo que llegan después de su bloque. Sin ver en la app:
una imagen dentro de unas columnas, y un miembro que solo lee (los dos, con pruebas automáticas).

**C3d, en marcha** (2026-12-22). Hecho:

- El panel de administración entero (`docs/FOLIO_CLOUD_PANEL.md`): invitaciones, cuentas, límites, copias del servidor, correo, errores y
  registro. Probado con `tests/admin.rs` y en Chromium contra el servidor real con una passkey virtual. Sin probar: una passkey de
  verdad, Firefox, Safari y un teléfono.
- `https`/`wss` en la app y la dirección de quien llama detrás de un proxy (`tests/tls.rs`, solo en Linux).
- **Entrar con otra cuenta en el mismo equipo** fallaba: el identificador del equipo era de la cuenta anterior. Ahora Folio se hace
  otro y repite la petición, sin gastar el código ni la passkey.

Lo que queda de la C3d y qué va en cada fase: `docs/PLAN_FOLIO_CLOUD.md`, 10.1. La imagen de Docker, al final. Solo en Windows y con el dueño: Windows Hello.

En Linux no hay `x.ps1`: se usa `cargo` directamente, con `CARGO_PROFILE_DEV_DEBUG=line-tables-only` y las dependencias de sistema de
`.github/workflows/ci.yml`. Con poco disco, compilar por paquetes (`-p`) y sin `folio-meeting-worker`.

## El servidor propio

```sh
cargo run -p folio-cloud -- home --data-dir <carpeta> --backup-dir <otra> --listen 127.0.0.1:23650 --admin-listen 127.0.0.1:23651
```

Con `public` en vez de `home`, el servidor público de Folio (planes y personas sin límite), en otra carpeta.

El panel, en `http://127.0.0.1:23651`. Pruebas: `cargo test -p folio-cloud --test home` y, con la imagen hecha, `tools/ci/cloud-own.sh`.

**El certificado, sin internet:** con [Pebble](https://github.com/letsencrypt/pebble) (`-dnsserver` a su `pebble-challtestsrv` con todo a `127.0.0.1`),
Folio en el puerto 5001 (`--listen 127.0.0.1:5001`) y `--acme-directory`. Pebble usa un certificado que Folio no acepta: delante, un proxy
HTTP que mande `X-Forwarded-Proto: http`, y en su `wfe/wfe.go` cambiar `Scheme: "https"` por `"http"` en la comprobación del JWS.
