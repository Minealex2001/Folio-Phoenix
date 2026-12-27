# Folio Cloud: cuentas y claves (fases C3a, C3b y C3c)

Qué claves hay, cómo se guardan y se reparten, con qué formato y qué puede ver el servidor. El plan está en
`docs/PLAN_FOLIO_CLOUD.md` (§ 6); el sellado de lotes, instantáneas y adjuntos (C2a) sigue igual y está en
`crates/cloud-proto/src/seal.rs`. Nada de esto ha tenido revisión externa (decisión del dueño): cada pieza es una llamada a
una primitiva conocida con etiquetas fijas, sin construcciones propias. La única composición nuestra es la confirmación de
clave que `spake2` no trae (abajo, «Usar un equipo con sesión»).

Código: `crates/cloud-proto/src/{crypto,opaque,account,names,recovery,roster,prf,link,api}.rs` (formatos, sin E/S),
`crates/cloud-server/src/{account,mail,setup_key,passkey,desktop,link}.rs` y `src/web/` (servidor),
`crates/sync/src/{account,manage,secrets,device,engine,link}.rs` y `src/passkey/` (dispositivo).

## Bibliotecas

| Crate | Versión | Para qué | Documentación |
|---|---|---|---|
| `opaque-ke` | 4.0.1 (exacta) | OPAQUE (RFC 9807): contraseña de la cuenta y de cada libreta con contraseña propia | https://docs.rs/opaque-ke/4.0.1 · https://www.rfc-editor.org/rfc/rfc9807 |
| `argon2` | 0.5.3 | Argon2id (RFC 9106) como función de estiramiento de OPAQUE | https://docs.rs/argon2/0.5.3 |
| `hpke` | 0.15.3 | HPKE (RFC 9180): la clave de una libreta sellada a cada miembro | https://docs.rs/hpke/0.15.3 · https://www.rfc-editor.org/rfc/rfc9180 |
| `chacha20poly1305` | 0.11.0 | XChaCha20-Poly1305 para envolver claves | https://docs.rs/chacha20poly1305/0.11.0 |
| `ed25519-dalek` | 3.0.0 | Firmas Ed25519 (RFC 8032), `verify_strict` | https://docs.rs/ed25519-dalek/3.0.0 |
| `hkdf` + `sha2` | 0.13.0 + 0.11.3 | HKDF-SHA256 (RFC 5869) con etiquetas de dominio | https://docs.rs/hkdf/0.13.0 |
| `subtle` | 2.6.1 | Comparaciones en tiempo constante | https://docs.rs/subtle/2.6.1 |
| `zeroize` | 1 | Borrar claves de la memoria al soltarlas | https://docs.rs/zeroize |
| `webauthn-rs` | 0.6.3 | WebAuthn en el servidor (MPL-2.0; su README cita una auditoría de SUSE) | https://docs.rs/webauthn-rs/0.6.3 · https://www.w3.org/TR/webauthn-3/ |
| `spake2` | 0.4.0 (exacta) | SPAKE2 sobre Ed25519 (código entre equipos). **Sin auditoría independiente**, lo dice su README | https://docs.rs/spake2/0.4.0 · https://www.rfc-editor.org/rfc/rfc9382 |
| `lettre` | 0.11.26 | SMTP con STARTTLS para los códigos (servidor; sin probar contra un servidor real) | https://docs.rs/lettre/0.11.26 |

`opaque-ke` 4 es de la generación anterior de RustCrypto: trae `curve25519-dalek` 4, `sha2` 0.10, `argon2` 0.5 y
`rand_core` 0.6 (con `OsRng`); conviven con las versiones nuevas del resto de Folio. Pruebas con vectores oficiales:
RFC 9180 A.2.1 y A.1.1 (HPKE), RFC 8032 prueba 1 (Ed25519), RFC 5869 A.1 (HKDF). Todos los analizadores tienen pruebas con
`proptest` (entradas al azar y un bit cambiado) y límites de tamaño.

## Las claves, de un vistazo

| Clave | Qué es | Dónde vive | Qué abre |
|---|---|---|---|
| Clave de cuenta (AK) | 32 bytes al azar, una por cuenta | En cada dispositivo con sesión, en el llavero (`folio-cloud/account-key/<cuenta>`); en el servidor solo envuelta (ranuras) | La identidad |
| Identidad | Par X25519 (recibir) + par Ed25519 (firmar), uno por cuenta | Privada: en el servidor sellada con la AK; pública: en claro | Sobres de libretas sin contraseña propia; firma la lista de dispositivos y los rosters |
| Clave de dispositivo | Ed25519, una por dispositivo | Llavero (`folio-cloud/device/<dispositivo>`); id y contador en `<datos>/cloud/device.json` | Firma lotes, instantáneas y adjuntos |
| Sesión | Token opaco de 32 bytes | Llavero (`folio-cloud/session/<dispositivo>`); el servidor guarda solo su SHA-256 | Nada: solo dice «este dispositivo de esta cuenta» |
| Clave de libreta (NK) | 32 bytes al azar por libreta **y época** | En memoria del dispositivo; en el servidor solo en sobres | Lotes, instantáneas y adjuntos de esa época |
| Clave de miembro (MK) | Par X25519 por miembro y libreta con contraseña propia | Privada: llavero (`folio-cloud/member-key/<cuenta>/<libreta>`) y en el servidor envuelta en ranuras; pública: en el roster | Sobres de esa libreta |

El servidor nunca guarda una clave con la que pueda abrir nada: la AK, la identidad privada, las MK y las NK solo están
envueltas con algo que él no tiene (la clave de exportación de OPAQUE, la clave de recuperación, la salida PRF de una passkey
o la clave privada de un miembro).

## Entrar: código por correo

- `POST /auth/email/start {email}` manda un código de 8 cifras (válido 10 minutos, `--code-ttl-secs`). El servidor guarda
  solo HMAC-SHA256(clave de códigos, correo ‖ 0 ‖ código); la clave de códigos está en el fichero de configuración (abajo),
  no en la base de datos. Límites: 5 intentos por código (después hay que pedir otro), 5 códigos por correo y hora
  (`--codes-per-email`), 30 por IP y hora (`--codes-per-ip`); se responde igual exista o no la cuenta.
- `POST /auth/email/verify {email, code, device, label, device_key}` da una sesión (90 días, se renueva al usarla, se puede
  revocar: `POST /auth/logout`, `DELETE /devices/{id}`) y dice si la cuenta es `new` o `ready`. **El código solo da una
  sesión sin demostrar** (ver «Qué puede hacer una sesión»).
- Con `--dev` el servidor no manda correos: `GET /dev/last-code?email=` devuelve el último código (solo en ese modo).
  Sin `--dev` hace falta `--smtp-host` y `--mail-from` (`--smtp-user`, `--smtp-password-file`, `--smtp-port`): STARTTLS
  con `lettre`. El envío real **no se ha probado**.

## Qué puede hacer una sesión

El servidor guarda en cada sesión si está **demostrada** (`sessions.proven`). El correo solo da una sin demostrar: no puede leer
claves, ranuras, equipos ni libretas, ni conectarse a `/ws`; el servidor contesta 403 `Unproven`. La demuestran:

- un login OPAQUE de la contraseña de cifrado;
- la prueba de la clave de recuperación (`POST /account/recover`);
- entrar con una passkey;
- un equipo con sesión que la aprueba («Usar un equipo con sesión»);
- crear la cuenta.

**Tener la AK no la demuestra**: un equipo robado la tiene en su llavero.

- La tabla `ROUTES` de `cloud-server/src/http.rs` dice qué pide cada ruta (`Public`, `Unproven`, `Proven`) y se aplica antes de la
  ruta (`Returning`: también con la cuenta borrándose). Una ruta que no esté en la tabla se rechaza, y una prueba recorre todas con una sesión sin demostrar. Sin demostrar solo se
  puede salir, registrar la primera contraseña y crear la cuenta si aún no tiene claves, probar la contraseña o la clave de
  recuperación y pedir ayuda a otro equipo.
- **Reautenticación:** aparte, y solo en memoria, 10 minutos por sesión tras un login OPAQUE o la prueba de recuperación. La exigen
  las passkeys (añadir y quitar), quitar un equipo, la clave de recuperación nueva, las ranuras y borrar una libreta; si falta, 403
  `ConfirmPassword`.
- **Contraseña olvidada:** entrar con una passkey o con la ayuda de otro equipo permite, durante 10 minutos, poner una contraseña
  nueva, y nada más de lo anterior. Son cosas que no tiene quien solo tiene el equipo quitado y el correo.
- **Prueba de recuperación:** HKDF-SHA256(los 19 bytes de la clave, sal `folio-cloud/recovery-proof/v1`, info = los 16 bytes del id de la cuenta). La
  sal es otra que la de la ranura, así que no ayuda a abrirla. El servidor guarda su SHA-256, que llega con la ranura al crear la
  cuenta o cambiar la clave. Intentos limitados como los de la contraseña, con su propia cuenta.
- Quitar un equipo borra sus sesiones. Si vuelve a entrar, sigue quitado hasta que su sesión se demuestre.

## Tu cuenta (C3d)

`cloud-server/src/own.rs`; en `folio-sync`, `Account::{change_email_start, change_email_finish, export, delete}` y `SignedIn::keep`.

- **Cambiar el correo** (`POST /account/email/start|finish`): pide reautenticación y un código al correo nuevo, guardado para esa
  cuenta y esa dirección: no sirve para entrar ni en otra cuenta. Un correo con cuenta da 409. Las claves no cambian, los demás
  equipos siguen dentro y la dirección anterior recibe un aviso y queda libre.
- **Descargar mis datos** (`GET /account/export`): JSON con lo que el servidor sabe (cuenta, equipos, passkeys, libretas por su id). Sin
  claves ni registros OPAQUE. Las libretas las descarga la app.
- **Borrar** (`POST /account/delete`): pide reautenticación; 409 si alguna libreta propia la usan otros. Cierra todas las sesiones y
  marca la cuenta para dentro de 30 días. Hasta entonces, quien entre y se demuestre solo puede conservarla (`POST /account/keep`),
  volver a demostrarse o salir: lo demás da 403 `Deleting {at_ms}`, también una sesión con solo el código. Lo que borra o suspende un
  administrador no lo deshace la persona (403 `Suspended`).
- **Avisos por correo:** equipo nuevo (al demostrarse su sesión; ni el primero ni uno conocido), passkey nueva, contraseña o clave de
  recuperación nuevas, correo cambiado y cuenta que se borra. Van en el idioma de la app (`Accept-Language`, que se guarda en la
  cuenta), o en los dos si no se sabe. Si un aviso no sale, la acción sigue adelante y queda en Errores del panel.

## OPAQUE

- Suite: OPRF Ristretto255, intercambio TripleDH sobre Ristretto255 con SHA-512, función de estiramiento Argon2id
  **m = 64 MiB, t = 3, p = 1**, sal fija `folio-cloud/opaque-ksf/v1` (la sal propia de cada usuario la pone el OPRF).
- Identificadores: cliente = el «dueño» del registro (`acct:<cuenta>` o `nb:<libreta>:<cuenta>`), servidor = `folio-cloud`;
  contexto `folio-cloud/opaque/v1`. Mensajes de 1024 bytes como máximo.
- La clave de configuración del servidor (OPRF y clave estática) está en un fichero aparte, `<datos>/server-setup.key` (o
  `--setup-key`): `FCSK` ‖ versión 1 ‖ longitud u16 ‖ configuración de OPAQUE ‖ clave de códigos (32 bytes); 0600 en Unix.
  Perderlo invalida todas las contraseñas (se entra con la clave de recuperación); robarlo junto con la base de datos
  permite probar contraseñas sin conexión, al ritmo de Argon2id.
- Rutas: `POST /opaque/register/start|finish`, `POST /opaque/login/start|finish`, con `scope` = cuenta o libreta. Intentos de
  entrada limitados por registro: al décimo fallo seguido, bloqueo de 15 minutos que se dobla con cada fallo (hasta 24 h); nunca se borra nada. `OpaqueReply.tries_left` dice al cliente cuántos intentos quedan si este falla.
- Al sustituir un registro, el registro nuevo y la ranura nueva van en la misma petición (`OpaqueFinish.slot`) y el servidor los
  cambia en la misma transacción: nunca queda una contraseña que abre la sesión y no la clave.
- Sustituir un registro ya existente, cambiar las ranuras de la cuenta o las de un miembro exige la
  reautenticación (la de una libreta, con su contraseña o con la MK). Mientras la cuenta no tenga claves, el registro se puede
  repetir: así se termina una creación que se cortó a medias.
- La clave de exportación (64 bytes) de OPAQUE nunca sale del dispositivo; de ella sale la clave que envuelve la ranura.

## Ranuras (la AK y las MK envueltas)

Formato de envoltura (`crypto::wrap`): `1` (versión) ‖ nonce (24) ‖ XChaCha20-Poly1305(clave, nonce, secreto de 32 bytes,
AD). Total 73 bytes.

Las de la AK son desde el 2026-12-25 de otra forma, renovable («Clave nueva al quitar un equipo»); esta sigue en las de las MK y en
las cuentas anteriores.

- AD de toda ranura: `folio-cloud/slot/v1\0` ‖ propósito ‖ `\0` ‖ tipo ‖ `\0` ‖ dueño, con propósito `account-key` o
  `member-key`, tipo `opaque`, `recovery` o `prf:<id de la credencial>` y dueño `acct:<cuenta>` o `nb:<libreta>:<cuenta>`. Una ranura no se puede mover
  a otra cuenta, a otro propósito ni a otro tipo.
- Ranura OPAQUE: clave = HKDF-SHA256(IKM = clave de exportación, sal `folio-cloud/opaque-wrap/v1`, info = propósito ‖ `\0` ‖
  dueño).
- Ranura de recuperación: clave = HKDF-SHA256(IKM = los 19 bytes de la clave de recuperación, sal
  `folio-cloud/recovery-wrap/v1`, info = propósito ‖ `\0` ‖ dueño).
- Ranura PRF, solo de la AK y una por passkey: clave = HKDF-SHA256(IKM = los 32 bytes de la salida PRF, sal
  `folio-cloud/prf-wrap/v1`, info = propósito ‖ `\0` ‖ dueño ‖ `\0` ‖ id de la credencial en base64url sin relleno).
- Clave de recuperación: 19 bytes al azar + 1 byte de comprobación (primer byte de SHA-256(`folio-recovery-v1` ‖ bytes)),
  en base32 de Crockford, 8 grupos de 4 (`XXXX-XXXX-…`); se acepta en minúsculas y con o sin guiones. Es el mismo formato
  que la clave de recuperación de las libretas locales (una prueba lo comprueba). Se puede saltar al crear la cuenta: sin
  ella, olvidar la contraseña pierde los datos.

## Crear la cuenta

1. Código → sesión (`state = new`).
2. Registro OPAQUE de la cuenta (obligatorio).
3. El dispositivo genera la AK y la identidad, y sube `PUT /account/setup`: identidad pública, identidad privada sellada,
   ranuras (OPAQUE y, si se quiere, recuperación), la lista de dispositivos firmada (versión 1, este dispositivo) y, con
   clave de recuperación, su prueba.
   - Identidad sellada: X25519 privada ‖ semilla Ed25519 (64 bytes) envueltas con HKDF-SHA256(AK, sal
     `folio-cloud/account-key/v1`, info `identity` ‖ cuenta) y AD `folio-cloud/identity/v1\0` ‖ cuenta. Al abrirla se
     comprueba que sus públicas son las que publica el servidor.
   - Huella de la identidad (para comparar a mano, C7): los 8 primeros bytes de SHA-256(`folio-cloud/fingerprint/v1` ‖
     X25519 ‖ Ed25519), en hexadecimal.

## Entrar en otro dispositivo

Código → sesión sin demostrar → login OPAQUE (o la prueba de la clave de recuperación) → `GET /account/keys` → abrir la ranura → abrir la identidad →
comprobar la lista de dispositivos con la clave Ed25519 de la identidad → si el dispositivo no está, añadirse y volver a
firmar (`PUT /account/devices`, versión + 1; el servidor solo acepta la versión siguiente). Si el dispositivo ya conocía la
cuenta (`account.json`), la identidad tiene que ser la misma. Con la clave de recuperación se puede poner una contraseña
nueva (`Account::reset_password`: registro OPAQUE nuevo y ranura nueva).

Lista de dispositivos: CBOR `Signed { body, signer, sig }`, con `body` = CBOR `{account, version, devices: [{id, ed25519,
added_ms}]}` y `sig` = Ed25519(identidad, `folio-cloud/device-list/v1\0` ‖ body), comprobada con `verify_strict`. Máximo
64 KiB y 256 dispositivos.

**Quitar un dispositivo** (C3c, `Account::remove_device`; exige haber demostrado la contraseña en los últimos 10 minutos):

0. Si la ranura de la contraseña es de una versión anterior y no se puede renovar, se pide la contraseña antes de nada.
1. `DELETE /devices/{id}`: el servidor borra sus sesiones, cierra su conexión, y contesta con el último contador que le aceptó.
2. La cuenta cambia de AK y de identidad («Clave nueva al quitar un equipo») y la lista se firma sin él; pasa a `removed: [{id, ed25519, removed_ms, last_counter}]` (campo que las versiones anteriores
   ignoran). Los demás siguen aceptando sus lotes hasta ese contador, y ninguno posterior aunque el servidor lo guarde. Si vuelve a
   entrar, sale de `removed`.
3. Las libretas que son de esta cuenta cambian de época.

Si se corta a medias, lo que falta queda en `<datos>/cloud/removals.json` (solo ids) y se termina solo, al arrancar el motor o al
volver la conexión, sin pedir otra vez la contraseña. También se puede repetir a mano. `last_counter` lo dice el servidor. Una
instantánea sellada por un equipo quitado se acepta.

**Un equipo robado, después de quitarlo.** Conserva lo que ya tenía: sus copias de las libretas, la AK, la identidad y las MK de su
llavero. Aunque su ladrón lea también el correo, el servidor no le da nada nuevo. Lo que queda:

- **Con lo que se llevó y la base de datos del servidor** abre lo que se escribió antes de quitarlo, y nada de lo posterior: la AK
  y la identidad son otras (apartado siguiente).
- **Las libretas con contraseña propia**: si el equipo guardaba su MK, esa MK sigue valiendo (no sale de la AK). Para esas, además,
  cambiar la contraseña de la libreta.
- **Una passkey guardada en ese equipo** sigue entrando si se sabe su PIN o su biometría. Hay que quitarla de la lista de passkeys:
  quitar el equipo no lo hace, porque el servidor no sabe en qué equipo está cada una.
- **Antes de quitarlo**, su sesión vale como la de cualquier equipo, y puede ayudar a entrar a otro.
- Con el correo se puede pedir ayuda a los demás equipos: no hay que dar nunca un código que no se haya pedido. También se pueden
  gastar los intentos de la contraseña y de la clave de recuperación, que se bloquean un rato.

**Clave de recuperación nueva** (`Account::new_recovery_key`, misma exigencia): sustituye la ranura; la anterior deja de abrir.

### Clave nueva al quitar un equipo

`cloud-proto/src/renew.rs`, `sync/src/ring.rs`, `cloud-server/src/rotate.rs` (2026-12-25). Quien quita el equipo hace una AK y una
identidad nuevas y lo manda todo en una sola llamada, `POST /account/rotate` (o entra entero o no entra nada):

- **Ranuras renovables (v2, 154 bytes).** De la clave de la ranura (contraseña, clave de recuperación o PRF) sale un par X25519
  (HKDF-SHA256, sal `folio-cloud/slot-pair/v2`); la AK va sellada a él con HPKE, y su pública va al lado envuelta con una clave
  sacada de la AK. Así, quien tiene la AK puede poner la siguiente sin pedir ningún secreto, y nadie más puede cambiar la pública.
  Lo que abre la cuenta sigue siendo lo mismo: contraseña, clave de recuperación y passkeys no cambian.
- **Una caja por equipo que se queda** (HPKE, a un par sacado de la semilla del equipo; su pública está en la lista firmada). El
  equipo la encuentra solo, sin preguntar nada. El que sale no tiene.
- **Claves anteriores**: las AK e identidades de antes, selladas con la nueva (como mucho 256). Con ellas se lee lo viejo; nada nuevo
  se sella con ellas. Los ajustes, los nombres, lo de Quill y las copias se vuelven a sellar al escribirse; los nombres de fichero
  en el servidor salen siempre de la primera, para que no cambien.
- **Sucesión**: la identidad vieja firma la nueva y la nueva firma que viene de la vieja. Los demás (miembros, equipos) la siguen
  desde la que conocían. Quien no pueda llegar por firmas a la identidad que da el servidor, la rechaza.

Después, cada libreta de la cuenta cambia de época. En las de otros, y en los equipos, lo hace el Folio de quien decide en cuanto lo ve
(`settle_sharing`, `settle_teams`); si quien quitó el equipo administraba un equipo, este cambia también de identidad.

El servidor comprueba: sesión demostrada, contraseña de los últimos 10 minutos (salvo para terminar una eliminación ya empezada), que
la sucesión salga de la identidad que tiene, que en la lista no entre nadie ni quede uno quitado, y que no aparezcan ranuras que no
había ni falte una renovable. Nunca ve ninguna clave.

**Versiones anteriores.** Una ranura v1 pasa a v2 sola la próxima vez que se use su secreto. Al quitar un equipo, las que sigan siendo
v1 dejan de valer: con la clave de recuperación, Folio avisa y ofrece crear otra; una passkey entra y pide la contraseña. Un equipo
que no haya publicado su clave de caja (con un Folio anterior) tiene que actualizarse y volver a entrar; un Folio anterior tampoco
puede entrar de nuevo en una cuenta que ya tiene ranuras v2. Con un servidor
anterior se hace lo de antes: solo la lista y las épocas.

**Límites.**

- Un servidor deshonesto **y activo**, con la Ed25519 robada, puede enseñar una sucesión falsa a quien todavía no haya visto la
  buena. La copia de su base de datos sola no basta.
- Un equipo que aún no se ha puesto al día sigue sellando un momento con la clave vieja.
- Las invitaciones pendientes de las libretas de la cuenta se anulan (el equipo robado podía conocerlas): hay que volver a mandarlas.
- El código de seguridad de «Compartir» cambia.

## Abrir la cuenta sin conexión (C3c)

`<datos>/cloud/account.json`, formato 2: servidor, correo, ids, las públicas de la identidad y la **identidad privada sellada con la AK**
(la misma envoltura que guarda el servidor). La AK y la sesión siguen solo en el llavero, así que el fichero solo no abre nada.
`Account::resume_local` la abre y comprueba que sus públicas son las fijadas. Un fichero de formato 1 pide una conexión, una vez.
Con conexión, el motor comprueba que el equipo sigue en la lista firmada; si el servidor ya no acepta la sesión (401), avisa una
vez y no vuelve a intentarlo.

El kv `local.sync.own_password` de la libreta (`0` o `1`) dice, también sin conexión, si se abre con la identidad o con la MK del llavero.

## Passkeys (C3b)

- **RP ID y origen:** `--public-url` (origen exacto) y `--rp-id` (su host o un dominio padre; por defecto, el host). Con `--dev`,
  `http://localhost:<puerto>`. Sin dirección pública no hay passkeys (501). La app de Android es otro
  origen, `android:apk-key-hash:<SHA-256 de su firma>`, que solo se acepta si la huella está en `android-cert.txt` (`src/android.rs`). **El RP ID no se puede cambiar después**: las
  passkeys quedan atadas a él. Para producción se propone `folio.com.es`, que sirve a la vez para `api.folio.com.es` y para la
  web; lo confirma el dueño antes de C3d.
- **Entrar** (`POST /auth/passkey/login/start|finish`): credencial descubrible, sin correo. Las opciones son iguales para todos
  salvo el reto y todos los fallos dan el mismo 401, así que nada dice si un correo tiene cuenta. El motivo va solo al registro.
- **Añadir y quitar** (`…/register/start|finish`, `GET /account/passkeys`, `DELETE /account/passkeys/{id}`): exigen haber
  demostrado la contraseña o la clave de recuperación en los últimos 10 minutos («Qué puede hacer una sesión»). El registro lo termina solo la sesión
  que lo empezó. Siempre con verificación de usuario y clave residente; 20 por cuenta.
- **Retos:** en memoria, 5 minutos (`--passkey-ttl-secs`), los gasta el primer intento, bueno o malo; 120 ceremonias por IP y
  hora (`--passkeys-per-ip`).
- **PRF** (WebAuthn nivel 3, extensión `prf`): entrada única y fija, `folio-cloud/prf/v1`. No puede depender de la cuenta
  porque al entrar todavía no se sabe cuál es; la salida ya es distinta en cada credencial, y la ranura ata cuenta y credencial.
  La salida nunca va al servidor: el cliente la quita de la respuesta, y el servidor rechaza (400) una respuesta que la traiga.
- Muchos autenticadores solo dan la salida al **usar** la passkey, no al crearla
  (https://developer.mozilla.org/en-US/docs/Web/API/Web_Authentication_API/WebAuthn_extensions#prf): entonces se pide usarla una
  segunda vez. Una passkey sin PRF se guarda igual: entra en la cuenta y la AK se abre con la contraseña o la clave de
  recuperación.
- **Quitar una passkey** borra la credencial y su ranura, pero no rota la AK ni cierra las sesiones: quien tuviera la passkey
  **y** una copia de la ranura de antes podría seguir abriendo la AK.

### Vía nativa

Interfaz `folio_sync::PasskeyProvider` (`crates/sync/src/passkey/`); fuera de ese módulo nadie sabe en qué sistema está. Antes de
abrir ningún diálogo, el cliente comprueba que el origen y el RP ID que manda el servidor son los de ese mismo servidor: uno
malicioso no puede pedir al sistema la passkey de otro dominio.

- **Windows:** `webauthn.dll`, cargada al usarla, si su versión de API es 8 o más (la que tiene las opciones con PRF;
  https://github.com/microsoft/webauthn/blob/master/webauthn.h). Si no llega, la página. Microsoft no documenta qué versiones de
  Windows Hello dan la PRF: se pregunta al autenticador y, si no la da, la passkey solo autentica. **Solo compila**: ninguna
  prueba abre el diálogo.
- **macOS: sin hacer; se usa la página.** Apple exige un dominio asociado, que va en los permisos de una app firmada: «You need to
  have an associated domain with the `webcredentials` service type»
  (https://developer.apple.com/documentation/authenticationservices/supporting-passkeys). Folio aún no está firmada.
- **Linux:** la página.
- **Folio en el navegador** (`passkey/web.rs` y `web.js`): el diálogo del navegador, desde la propia página de Folio. La salida PRF
  pasa a Folio sin salir de la página y se borra del búfer; al servidor va la credencial sin ella. Solo se ofrece si la página es
  del dominio del servidor: la que sirve ese mismo servidor, o `app.folio.com.es` con `api.folio.com.es`. Para lo segundo el servidor
  acepta ese origen además del suyo, y solo si su RP ID es `folio.com.es`: el servidor propio de alguien no acepta passkeys usadas en
  la web de Folio.

### La página (`/auth/desktop`)

RFC 8252: navegador del sistema, vuelta a `http://127.0.0.1:<puerto>` (dirección literal, § 7.3 y 8.3) y PKCE `S256` (RFC 7636).

1. Folio abre un puerto en 127.0.0.1, genera verificador, `state` y un par X25519 de un solo uso, y manda `POST
   /auth/desktop/start` (propósito, reto PKCE, `state`, puerto, clave pública, idioma). Recibe la dirección que abrir: en ella solo
   va el id del intento.
2. La página pide las opciones, usa la passkey, **sella la salida PRF para la clave de Folio** y manda la credencial sin esa salida
   y el sellado.
3. El servidor comprueba la credencial y redirige a `http://127.0.0.1:<puerto>/?code=…&state=…`. El código tiene 32 bytes, vale una
   vez y 2 minutos, y el servidor guarda su SHA-256. Folio comprueba `state` y manda el navegador a `/auth/desktop/done`, que no
   lleva el código en la dirección.
4. `POST /auth/desktop/exchange` con código y verificador: da la sesión (o el id de la passkey nueva) y el sellado. Un código o un
   verificador malos acaban el intento. Una passkey nueva se guarda aquí, y solo si la sesión es la que empezó.

Sellado: HPKE en modo base, DHKEM(X25519, HKDF-SHA256), HKDF-SHA256, **AES-128-GCM**, porque WebCrypto no tiene ChaCha20-Poly1305;
info `folio-cloud/prf-relay/v1`, AAD = id del intento ‖ `\0` ‖ id de la credencial. 80 bytes. Si el navegador no tiene X25519 en
WebCrypto, no se sella nada y la passkey solo autentica.

**Por qué el sellado pasa por el servidor y no por 127.0.0.1.** En la dirección quedaría en el historial, y mandarlo con `fetch` a
127.0.0.1 choca con la restricción de red local de Chrome, que pide permiso para las peticiones de una web a la propia máquina pero
no afecta a la navegación (https://developer.chrome.com/blog/local-network-access). El servidor lleva 80 bytes que no puede abrir y
los entrega solo con el código y el verificador.

Página sin dependencias ni recursos externos; CSP `default-src 'none'` con script, estilo y conexión solo propios, sin
`unsafe-*`; no se puede incrustar; `no-store` y `no-referrer`. Sus llamadas exigen `Origin` propio y JSON. 5 intentos por página.

**Lo que la página no protege.** El servidor sirve su JavaScript, así que **un servidor malicioso o tomado podría servir una página
que se quede con la salida PRF**, y con la ranura que ya tiene abriría la AK. Es la misma confianza que pedirá la app web; la vía
nativa, la contraseña y la clave de recuperación no la necesitan. Un enlace que mande otra persona no le da nada: el código vuelve
al 127.0.0.1 de quien usa la passkey y sin el verificador no vale; por eso la página dice que se siga solo si la abrió Folio.

## «Usar un equipo con sesión» (C3b)

Solo para recuperar el acceso: el equipo nuevo ya entró en la cuenta (correo o passkey) pero no puede abrir la AK. Al mandarla, el
servidor da por demostrada la sesión del nuevo.

- **Código:** 12 caracteres en base32 de Crockford, `LLLL-SSSS-SSSS`. Los 4 primeros identifican el intento y los ve el servidor; los
  8 últimos son el secreto (40 bits) y no salen de los equipos. Lo **enseña** el equipo con sesión y se escribe en el nuevo.
- **PAKE:** SPAKE2 sobre Ed25519. Cada ejecución permite a quien esté en medio probar un solo código, y nada se puede probar sin
  conexión. Se eligió `spake2` (RustCrypto, el de Magic Wormhole en Rust) por ser el mantenido; CPace es todavía un borrador
  (https://datatracker.ietf.org/doc/draft-irtf-cfrg-cpace/) y sus crates son de un solo autor o de un borrador antiguo.
- **Contexto atado** (identidades de SPAKE2, HKDF y AD): `folio-cloud/link/v1\0` ‖ cuenta ‖ intento ‖ ejecución (u32 BE) ‖ equipo con
  sesión (id, Ed25519) ‖ equipo nuevo (id, Ed25519) ‖ localizador. Si el servidor dice cosas distintas a cada lado, las claves
  salen distintas.
- **Confirmación** (RFC 9382, § 4): HMAC-SHA256 de contexto ‖ pA ‖ pB, con una clave por lado; `confirm-host`, `confirm-guest` y `wrap`
  salen de HKDF-SHA256(secreto de SPAKE2, sal `folio-cloud/link/v1`, info = etiqueta ‖ `\0` ‖ contexto).
- **Pasos:** el equipo con sesión manda pA; el nuevo, con el código, contesta pB y su confirmación; el equipo con sesión la comprueba
  y **solo entonces** manda la suya y la AK envuelta (`crypto::wrap`, AD = contexto); el nuevo la comprueba, la abre, comprueba que
  abre la identidad de la cuenta y se añade a la lista firmada.
- **Límites:** 5 minutos (`--link-ttl-secs`), 3 códigos equivocados y 5 localizadores equivocados, 20 peticiones por cuenta y hora, una
  a la vez por equipo nuevo. Se cancela desde los dos lados y se usa una vez. Todo en memoria: reiniciar el servidor lo cancela.
- Solo puede enseñar un código un equipo de la lista firmada de la cuenta. El aviso llega por `/ws` (`LinkRequested`, `LinkEnded`)
  y, si no hay conexión, con `GET /link`.
- **Lo que queda en manos de la persona:** quien tenga el correo puede pedir un código, pero necesita que alguien se lo dé desde un
  equipo con sesión. La pantalla (C3c) tiene que enseñar qué equipo lo pide y desde cuándo.
- Un servidor malicioso puede impedir que funcione y gastar los intentos; no puede obtener la AK salvo acertando el secreto (3
  intentos de 2⁴⁰ por petición).

## Libretas: épocas y sobres

- Cada libreta tiene una NK por época. De la NK salen las claves de lote, instantánea y adjunto de C2a
  (`NotebookKeys::derive(NK, libreta, época)`) y un compromiso, `key_check` = HKDF-SHA256(NK, sal
  `folio-cloud/notebook-key-check/v1`, info = libreta ‖ época en big-endian), que va en el roster firmado: un dispositivo
  rechaza una NK que no coincida, así que el servidor no puede colar una clave suya.
- Sobre: HPKE en modo base, DHKEM(X25519, HKDF-SHA256), HKDF-SHA256, ChaCha20-Poly1305; info `folio-cloud/notebook-key/v1`;
  AAD = libreta ‖ época (u32 BE) ‖ cuenta ‖ (`identity` o `member`) ‖ clave pública del destinatario. Contenido: la NK.
  Formato: clave encapsulada (32) ‖ cifrado (48) = 80 bytes.
- **Sin contraseña propia:** el sobre va a la X25519 de la identidad de cada miembro.
- **Con contraseña propia:** cada miembro tiene su MK; el sobre va a la MK pública (que está en el roster). La MK privada se
  guarda en una ranura OPAQUE del ámbito de la libreta (`nb:<libreta>:<cuenta>`, propósito `member-key`) y, si se quiere, en
  una ranura de recuperación de la libreta. En un dispositivo nuevo de la misma cuenta hacen falta la contraseña de la
  libreta (o su clave de recuperación); después la MK queda en el llavero.
- **Época nueva** (quitar un miembro o rotar): NK nueva sellada solo a los que siguen. El servidor la acepta solo si la época
  es la siguiente, empieza en el siguiente número de lote (`from_seq` = cabeza + 1, en la misma transacción; si llegó un lote
  entre medias responde 409 y el dueño reintenta) y trae sobres para todos los miembros actuales. Las épocas anteriores se
  siguen leyendo con su NK. Un miembro que entra después recibe los sobres de todas las épocas que tiene el dueño (lee el
  historial); su rol empieza en la época actual.

- **Cambiar la contraseña de una libreta** (C3c, `Account::set_notebook_password`): la prueba es tener la MK. `POST
  /notebooks/{id}/prove` da un reto al azar de 32 bytes sellado a la MK pública del roster (HPKE como los sobres, info
  `folio-cloud/member-proof/v1`, AAD = libreta ‖ cuenta); devolverlo abierto autoriza 10 minutos a sustituir el registro y la ranura
  de esa libreta. La MK, los sobres y la clave de recuperación de la libreta no cambian.

### Poner o quitar la contraseña (C3e)

- `Account::set_own_password` → `POST /notebooks/{id}/rekey` (protocolo 1.9), en una sola transacción del servidor: el roster firmado
  siguiente, con una época y una NK nuevas, y los sobres de **todas** las épocas para el destinatario nuevo (la MK al ponerla, la
  identidad al quitarla). Sustituye los sobres y ranuras anteriores; al quitarla se borra también el registro OPAQUE. O está todo
  o no ha cambiado nada, y repetirlo es inocuo.
- El servidor lo acepta solo del propietario, con un único miembro, con la versión y la época siguientes, un sobre por época y, al
  poner contraseña, con el registro OPAQUE recién hecho en esa sesión.
- La MK nueva se guarda en el llavero justo antes de pedirlo: si se pierde la respuesta, la libreta se sigue abriendo.
- **Volver a cifrar lo que ya está en la nube** (opcional): sin ello, quien guardara la AK y los sobres viejos podría abrir lo de
  antes. El motor sube una instantánea con la NK nueva y `POST /notebooks/{id}/purge` borra los lotes que cubre; luego cada adjunto
  se sube con su id nuevo y se borra el viejo. Va en segundo plano y sigue donde iba (`local.sync.reseal`, dentro de la libreta).
- La purga la firma la clave del dispositivo (contexto `PURGE_CTX`, cuerpo = libreta, época, hasta qué lote y qué adjuntos). Solo el
  propietario, en la época actual, y nunca lotes que no cubra una instantánea de esa época.
- Los demás equipos ven en el roster firmado que el tipo de acceso cambió (`OpensAnotherWay`), olvidan la MK que tuvieran y vuelven a
  pedir el acceso.
- **Límite:** un adjunto que el equipo que vuelve a cifrar no tiene (sin bajar, o el audio de una reunión no pedido) sigue en la nube
  con la clave vieja, que ya no está en ningún sobre para la AK. Los que nadie usa se van a los 30 días.
- La contraseña nunca se escribe en el disco. Lo que se apunta junto a la libreta es solo qué falta por hacer.

## Nombres de las libretas (C3c)

Cada cuenta pone el suyo a cada libreta; los demás miembros no lo ven. Clave = HKDF-SHA256(AK, sal `folio-cloud/account-key/v1`, info
`notebook-names` ‖ cuenta). Texto = longitud (u16 BE) ‖ UTF-8 ‖ ceros hasta 64, 256 o 1024 bytes. Envoltura `1` ‖ nonce (24) ‖
XChaCha20-Poly1305 con AD `folio-cloud/notebook-name/v1\0` ‖ cuenta ‖ libreta. El servidor solo acepta esos tres tamaños. Un nombre
que no abre (movido de otra libreta, o cambiado) se da por desconocido.

## Lo que una libreta guarda de cada persona (C3e)

Los miembros de una libreta comparten su clave. Las conversaciones y la memoria de Quill, las cuentas y suscripciones de
calendario y las voces conocidas van además cifradas valor a valor con una
clave propia: HKDF-SHA256(AK, sal `folio-cloud/account-key/v1`, `notebook-own` ‖ cuenta ‖ libreta). Código:
`crates/store/src/crdt/own.rs` y `AccountKey::own_key`.

- Valor = `1` ‖ nonce (24) ‖ XChaCha20-Poly1305(JSON con espacios hasta un múltiplo de 64). Datos asociados:
  `folio-cloud/own-value/v1\0` ‖ documento ‖ `\0` ‖ entrada: un valor no vale en otro sitio.
- Solo cuenta lo que escribió esa misma cuenta: otro miembro puede estropear una entrada, no hacerla pasar por suya ni leerla.
- Los demás miembros ven cuántas conversaciones, mensajes y recuerdos hay, cuándo cambian y su tamaño aproximado, y el
  identificador al azar de cada uno. De qué páginas aprendió Quill no se ve (va con un resumen con clave), ni de qué reunión es
  cada hablante. Lo mismo con cuántas cuentas, suscripciones y voces tiene cada uno.
- Lo que trajo cada calendario es un fichero aparte: comprimido, sellado para su dueño (como las imágenes de los chats) y otra vez con la clave de
  la libreta. Su id sale de la clave del dueño y de lo que dice. El servidor ve cuántos hay, su tamaño y cuándo cambian.
- La contraseña o el token de una cuenta de calendario no va en ningún documento, ni siquiera cifrado, ni dónde lo guarda cada equipo.
- Las fotos de los chats van al servidor como adjuntos aparte, cifradas antes con esa clave (datos asociados `folio-cloud/own-file/v1\0` ‖
  id). Su id = HKDF-SHA256(clave, sal `folio-cloud/own-file/v1`, SHA-256 del fichero en hexadecimal). Los ids van sin cifrar en el
  documento, para que los equipos de los demás miembros digan al servidor que siguen en uso y no se borren.
- La clave no se guarda: se deriva al empezar a sincronizar. Si la AK cambiara, los valores se vuelven a escribir con la nueva.

### Adjuntos en trozos (C3e)

- Un adjunto de más de 32 MB va en objetos sellados de tipo adjunto, cada uno con sus bytes y nada más, con id `<id del adjunto>-<n>`.
  El del propio adjunto no lleva contenido: su cabecera cifrada dice el tamaño y el del trozo (`size`, `part`).
- Quien lo baja comprueba el SHA-256 del conjunto antes de guardarlo: trozos cambiados de sitio o de fichero no valen. El servidor ve
  qué trozos van juntos, que es lo mismo que ver el tamaño del fichero entero.

## Índice de Quill (C3e)

- Los vectores de cada página van en un objeto sellado de tipo 4 (`Kind::Index`), con su propia clave (`"index"`, HKDF de la NK
  como las demás). Los lee cualquier miembro de la libreta y los firma alguien que pueda escribir. Desde la versión menor 7.
- Id en el servidor: el de los adjuntos (HMAC con la clave de ids) sobre SHA-256(`folio/quill-index/v1\0` ‖ modelo ‖ página ‖
  resumen de cada trozo, cada uno con su longitud en u32 big-endian). Ese mismo resumen va dentro y se comprueba al abrir.
- Contenido: versión (1) ‖ resumen (32) ‖ dimensión (u16) ‖ trozos (u32) ‖ por trozo, `0`, o `1` ‖ escala (f32) ‖ un byte con
  signo por número.
- Relleno: hasta 64 KiB, a múltiplos de 4 KiB; después, de 64 KiB. El servidor ve cuántas páginas tienen índice, su tamaño
  aproximado y cuándo se suben o se piden. Los que ya no se usan se borran a los 30 días, como los adjuntos.

## El buzón de una libreta bloqueada (C3e)

- «Sincronizar con la libreta bloqueada» no guarda ninguna clave nueva. En `<libreta>/cloud-box/` solo hay lo que el servidor ya
  tiene o va a tener: lotes y adjuntos sellados, la instantánea, el roster con las listas de dispositivos y los sobres de la cuenta.
- En claro quedan los ids de la libreta, la cuenta y el equipo, y hasta qué lote tenía la libreta. Qué cambio es cada lote enviado
  se apunta dentro de la libreta, cifrado con ella.
- Quien tenga el disco **y** las claves de la cuenta de ese equipo (llavero) puede abrir esos lotes; con ellas también podría
  pedírselos al servidor. Con el disco solo, no.
- Al desbloquear, todo pasa por las comprobaciones de siempre: firma, lista de dispositivos, rol, época y contador.
- Los resúmenes de 8 bytes de cada registro solo detectan ficheros estropeados; no protegen de nadie.

## Versiones de las páginas (C4)

`folio_cloud_proto::versions`. Cada versión es un objeto sellado (`Kind::Version = 5`; su `aux`, el id de la versión, y su contador, la hora
en que se tomó) y una ficha: `wrap(about_key de la época, len u16 || CBOR || ceros)`, rellenada a 256, 1024 o 2048 bytes, con el AD
`"folio-cloud/version-about/v1\0" || libreta || época || versión`. La ficha dice de qué página es, título, motivo, etiqueta, bloques y equipo.

- Cada equipo sube las que toma y guarda la lista de todas; el contenido solo se baja al abrir una.
- El servidor borra las que pasan de los días del plan. Al cambiar de época borra las anteriores y cada equipo vuelve a mandar las suyas.
- Lo que se guarda en el equipo no se recorta nunca por esto.

## Copias de seguridad en la nube (C4)

`folio_cloud_proto::backup`. Es el mismo `.foliobackup` que Folio guarda en una carpeta, sellado con una clave que sale de la **AK**, la cuenta y
la copia (no de la libreta), en trozos de 8 MiB: `wrap(clave, trozo)`, con el AD `"folio-cloud/backup-piece/v1\0" || cuenta || copia || n || total`.
El último se rellena a múltiplos de 64 KiB. La ficha (1024 bytes) lleva el nombre de la libreta, el tamaño y el SHA-256 del fichero, la hora, el equipo y si
pide contraseña. Una libreta con contraseña va además cifrada con ella: la AK sola no la abre.

- Cuenta cuando han llegado todos los trozos (`POST /backups/{id}/done`). Desde ahí, `locked_until`: el servidor no la borra antes por ninguna
  ruta. Una que se queda a medias se tira al cancelar, o al día.
- Las copias son de la cuenta: siguen ahí si se borra la libreta de la nube, y se van con la cuenta.

## Espacio y borrado (C3c)

- **Qué ocupa (C4):** `GET /account/space` lo reparte por libreta en páginas, adjuntos, audio, historial y copias. `POST /notebooks/{id}/clean` quita los adjuntos que
  ninguna página usa, el audio o el historial. Los adjuntos sin uso se van solos a los 30 días.
- **Espacio:** el del plan de la cuenta (el de Gratis empieza en 1 GB, `--quota-bytes`), o el suyo si tiene uno propio (`accounts.quota_bytes`).
  Cuenta lo sellado de las libretas de las que es dueña y sus copias, que no pueden pasar del 80 %. Lotes, instantáneas y adjuntos que no caben se rechazan con `QuotaExceeded {quota, used}`
  (HTTP 507). El dispositivo no pierde nada: lo guarda, lo dice (`SyncProblem::NoSpace`) y lo reintenta. Un adjunto rechazado no
  detiene el texto.
- **Con la cuenta llena:** antes de rechazar nada, el servidor borra los lotes que ya cubre una instantánea, sin esperar a los 30 días
  de retención. Una instantánea que no cabría entra si, descontados los lotes que sustituye, la cuenta queda dentro del límite o
  con menos de lo que tenía; esos lotes se borran en el momento. Borrar una página es también un lote: los de hasta 64 KiB pueden
  pasarse del límite hasta un 1/64 de él (4 MiB como mucho, en total), y el servidor pide entonces una instantánea. Los adjuntos de
  las páginas borradas siguen en el servidor, y el historial del CRDT también ocupa: borrar páginas puede no bajar el espacio usado.
- **Borrar una libreta** (`DELETE /notebooks/{id}`, solo su dueño y con la reautenticación, salvo una que aún no tiene contenido porque su
  primera subida falló): se borran lotes, instantáneas, adjuntos, sobres, nombres, miembros y
  registros. Queda el id, para que los demás equipos sepan que se borró (`SyncProblem::Deleted`) y no se pueda reutilizar. Las copias
  de los equipos se quedan.
- **Dejar de sincronizar** (`Account::unlink`): solo cambia el fichero del equipo, que vuelve a ser una libreta local de su dueño.

## Roster firmado

- CBOR `Signed` con `body` = `{notebook, version, owner, own_password, epochs: [{epoch, from_seq, key_check}], members:
  [{account, identity {x25519, ed25519}, member_key?, roles: [{from_epoch, role?}]}]}` y firma Ed25519 de la identidad del
  dueño sobre `folio-cloud/roster/v1\0` ‖ body. Máximo 512 KiB, 1024 miembros, 4096 épocas; épocas desde 1 sin huecos.
- Cada dispositivo fija el dueño la primera vez que ve la libreta (kv `local.sync.owner`, del dispositivo: cuenta, clave
  Ed25519 y versión) y rechaza después un roster sin firmar, firmado por otra clave o con una versión menor. Si el dueño
  es esta misma cuenta, su clave tiene que ser la de la identidad abierta con la AK. Un traspaso de propiedad lo firma el
  dueño anterior y el servidor guarda la cadena (`roster_handovers`). `Account::transfer_ownership` lo hace: pide la contraseña, solo a un miembro con la cuenta activa y con
  sitio, y el anterior queda de editor. Quien ve la libreta por primera vez después se fía del dueño de ese momento. El equipo guarda también
  quién firmó el traspaso (`handed_by`), para poder comprobar esa misma versión otra vez.
- También se fijan las versiones de las listas de dispositivos de los miembros (`local.sync.devices.<cuenta>`): el servidor
  no puede devolver una más vieja.
- El rol se comprueba **por época**: un lote se acepta solo si lo firma un dispositivo de la lista firmada de una cuenta que
  podía escribir en la época del lote y si su número de lote cae dentro de la ventana de esa época (antes del `from_seq` de
  la siguiente). Así los cambios de un miembro quitado hechos cuando era miembro siguen valiendo, y los que intente meter
  después con la clave vieja se rechazan aunque el servidor los guarde. Las instantáneas se importan con los escritores de
  todas las épocas hasta la suya; los adjuntos, de cualquier miembro de su época. En el almacén, `crdt_import_with` con
  `ImportAuth::Writers` comprueba además a los autores de cada cambio.

## Invitaciones (C7)

`cloud-proto/src/invite.rs`, `sync/src/share.rs` y `cloud-server/src/invites.rs`. El servidor las lleva y no decide nada:
miembro es quien nombra el roster firmado, y ese solo lo escribe un equipo del dueño.

1. El dueño crea un **secreto** de 32 bytes y firma la invitación (`folio-cloud/invite-body/v1\0`): id, libreta, dueño, papel
   (editor o lector, nunca dueño) y caducidad (7 días). El nombre de la libreta y quién invita van en una **tarjeta** de tamaño
   fijo cifrada con el secreto. El secreto va, además, envuelto con la AK para los demás equipos del dueño.
2. Por **correo**: si la dirección tiene cuenta, el secreto se sella a su identidad (HPKE); si la crea después, lo sella
   entonces un equipo del dueño. El correo no lleva el secreto. Por **enlace**: `<servidor>/i#<id>.<secreto>`; lo que va tras la
   `#` no lo manda ningún navegador. Un enlace vale para una persona.
3. Quien acepta firma con su identidad (`folio-cloud/invite-accept/v1\0`) su cuenta, su identidad, la parte pública de su MK si la
   libreta tiene contraseña, y **quién cree que es el dueño**; todo lleva un HMAC con el secreto. Con contraseña, registra antes
   la suya (OPAQUE) y deja su ranura, que el servidor guarda aparte hasta que entra.
4. Un equipo cualquiera del dueño comprueba firma, HMAC, caducidad, que el dueño sea él y que nadie haya usado ya la
   invitación (`RosterMember.invites`), y firma el roster con la persona dentro y las claves de todas las épocas selladas para ella.

Así, en una invitación por enlace un servidor no puede cambiar la identidad de ninguno de los dos: no tiene el secreto. En
una por correo la identidad de cada uno la dice el servidor, y eso lo descubre comparar la huella. Quien acepta fija al dueño
de la invitación (`invited-by`, en el llavero) y al unirse no se fía de otro.

- **De editor a lector**: empieza una época, para que valga lo que escribió antes y nada de después. Al revés, no hace falta.
- **Abandonar**: el servidor corta el acceso al momento (`departures`; un roster anterior no lo devuelve) y el siguiente equipo
  del dueño que se conecta cambia las claves.

## Equipos (C7)

`cloud-proto/src/team.rs`, `sync/src/team.rs` y `cloud-server/src/teams.rs`; el porqué, en `docs/FOLIO_CLOUD_EQUIPOS.md`. Un equipo tiene
una **identidad** (X25519 + Ed25519) como la de una cuenta, que es dueña de sus libretas, y una **clave de equipo** de 32 bytes.

- **Documento** (`TeamDoc`), firmado por la identidad (`folio-cloud/team/v1\0`) y con versión: personas (cuenta, identidad, papel),
  acceso de cada libreta, quién estuvo antes y las identidades anteriores. Se comprueba como un roster: cada equipo fija la
  identidad que conoce (`folio-cloud/team/<cuenta>/<equipo>`, en el llavero; la primera, la de la invitación), sigue los traspasos firmados
  y rechaza una versión anterior.
- **Lo sellado va dentro del documento**, así que también va firmado. A cada persona, la clave del equipo (HPKE,
  `folio-cloud/team-key/v1`); a quien administra, además, la parte privada de la identidad (`folio-cloud/team-identity/v1`). El AAD lleva equipo,
  identidad del equipo, cuenta y clave pública de quien lo recibe.
- **Cada identidad tiene su propio id** (`TeamDoc::owner`, distinto del id del equipo): un roster no cambia nunca la clave de un miembro que ya
  tiene. Las anteriores van envueltas con la nueva, para poder traspasar las libretas que falten.
- De la clave del equipo salen, con HKDF (`folio-cloud/team-keys/v1`), la del nombre y el icono (512 bytes fijos), la de los nombres de las
  libretas y la que envuelve las claves anteriores. El nombre de una libreta a la que solo entran algunos se sella a cada uno
  (`folio-cloud/team-notebook-name/v1`), no con la clave del equipo.
- **Invitación** (`folio-cloud/team-invite/v1\0`) y **aceptación** (`folio-cloud/team-accept/v1\0`): como las de una libreta, firmadas por la
  identidad del equipo. Enlace: `<servidor>/i#t.<id>.<secreto>`. El secreto se guarda para cualquiera que administre.
- **Quitar a alguien**: clave de equipo nueva, y época nueva en cada libreta en la que estaba. **Si administraba** (o deja de administrar): además,
  identidad nueva; la vieja firma el documento y el roster que traspasa cada libreta, y las épocas anteriores se sellan a la nueva.
- **Libreta con contraseña**: el equipo no tiene MK; sus sobres van a su identidad. Quien quiere entrar elige su contraseña (OPAQUE y ranura,
  como al aceptar una invitación) y firma una petición con la parte pública de su MK (`folio-cloud/team-ask/v1\0`); al verla, un equipo de quien
  administra la mete en el roster. **Quien administra el equipo puede abrir esas libretas sin su contraseña**: tiene la identidad del equipo.

El servidor comprueba firma y versión del documento, que quien entra haya aceptado y que al dejar alguien de administrar cambie la identidad.
No puede añadir a nadie ni abrir nada. Lo que hace solo es quitar: en la misma transacción que guarda el documento, corta el acceso a las
libretas y baja a lector a quien toque, sin esperar a los rosters.

## Calendario conjunto (C7)

- En el documento `cal` de la libreta va un registro por calendario enseñado: de quién es, nombre, color, SHA-256 de su contenido y hora. Vale solo si
  lo escribió la persona que nombra (el autor de cada cambio lo firma su dispositivo).
- Los eventos (título, hora, lugar y repetición) son un fichero aparte, comprimido y sellado como un adjunto con la clave de la libreta: lo puede abrir
  cualquiera que esté en ella, y nadie más. El servidor ve su tamaño y cuándo cambia.
- Dejar de enseñarlo quita el registro y el fichero deja de estar en uso, así que el servidor lo borra. Quien ya lo tenía puede haberlo guardado.

## Presencia (C7)

`cloud-proto/src/presence.rs` y `sync/src/engine/presence.rs`. Quién está en una libreta y dónde: página, bloque y selección, nunca
un texto. Va sellada con las claves de la época (clave propia `presence`, `Kind::Presence`), con el tamaño rellenado y un
contador que no baja, para que el servidor no repita una antigua. No se guarda: el servidor la pasa a quien esté conectado
y la olvida. Se repite cada 20 s y a los 50 s sin noticias se da a alguien por ido. Como los lotes, no la aceptan los demás si no
viene de un miembro del roster.

## Comentarios y chat (2026-12-26)

`store/src/talk.rs`. Cada persona tiene en la libreta un documento propio (`talk:<miembro>`) con lo que dice: sus mensajes, sus comentarios y lo que da por
resuelto. Nadie escribe en el de otro, así que nadie puede cambiar ni borrar lo que dijo otra persona, ni firmar por ella.

- Quien edita lo envía en sus lotes de siempre. Quien solo lee, en lotes de otro tipo (`Kind::Talk = 7`, con la clave de los lotes; el tipo va firmado): de quien lee, el servidor
  no admite otros, y nunca uno de más de 256 KiB.
- Quien recibe un `Kind::Talk` solo acepta en él el documento de quien lo firma; con cualquier otro dentro, se rechaza entero antes de aplicar nada.
  Un lector que cambiara su Folio no podría escribir en una página aunque el servidor le ayudara.
- El servidor ve que alguien ha enviado algo, cuándo y su tamaño, no si es un comentario o el chat, ni lo que dice.
- Hasta dónde ha leído cada uno se queda en su equipo.

## Páginas publicadas (C8)

`cloud-proto/src/page.rs`. Una página es un índice (`Manifest`) y sus ficheros. Hay dos formas:

- **Cualquiera:** en claro, a propósito y tras preguntarlo. El servidor solo acepta el HTML que escribe Folio (lista de etiquetas y atributos) y lo enseña
  aislado, sin scripts ajenos.
- **Solo con el enlace:** una clave de 32 bytes al azar que va detrás de la `#` del enlace; el navegador no la envía. Cada fichero se sella con
  AES-256-GCM, con la dirección de la página y su número como datos asociados. El nonce sale de la clave, esos datos y el SHA-256 del contenido: el mismo
  contenido da lo mismo (no se vuelve a subir) y otro da otro nonce. Los textos se rellenan. El servidor ve cuántos ficheros son, su tamaño, y nada de lo que dicen.

Lo que cada cuenta guarda de lo suyo (título, página, opciones y la clave del enlace) va sellado con la clave de la cuenta. El visor lo sirve el servidor:
uno malicioso podría cambiarlo para quien abra el enlace en el navegador. Folio, al duplicar, no lo usa.

## Ajustes de la cuenta (2026-12-25)

Un documento por cuenta (`cloud-proto/src/settings.rs`, `/account/settings`, tabla `account_settings`): los ajustes que se comparten entre
los equipos y las claves de los proveedores de IA y de los buscadores.

- **Clave:** HKDF de la AK con `account-settings` y la cuenta. Solo la tiene quien puede abrir la cuenta; una sesión que solo ha
  demostrado el correo no llega ni a los bytes (`Proven`).
- **Forma:** `wrap(largo ‖ CBOR ‖ ceros)`, rellenado a 4, 16, 64 o 256 KiB, con la cuenta como datos asociados.
- **Dentro**, por cada ajuste: valor (JSON), cuándo, en qué equipo y, si se cambió en dos sitios, también el otro valor.
- **Orden:** el servidor solo guarda el último, y acepta uno nuevo si va sobre la revisión que tiene; si no, 409 y se rehace.
- **En cada equipo** solo queda un resumen con clave de cada valor (`digest`), nunca el valor: las claves van de llavero a llavero.
- **No viajan:** contraseñas de calendarios, secretos de herramientas externas ni nada de una libreta. En un ordenador ajeno, tampoco
  las claves de los proveedores.
- **Pendiente:** un servidor malicioso puede devolver un documento anterior de la misma cuenta; no puede escribir uno.

## Qué ve el servidor y qué no

Ve: correos, ids de cuentas, dispositivos, libretas y miembros; claves públicas (identidades, dispositivos, MK); los
rosters y listas de dispositivos (firmados, en claro: quién es miembro de qué, con qué rol y desde qué época); tamaños
(rellenados por tramos), horas y número de lotes; IP de las conexiones; si una libreta tiene contraseña propia; el
tamaño en tres tramos del nombre de cada libreta y si tiene; espacio usado; etiqueta y último uso de cada equipo; el
idioma de la cuenta; qué adjuntos son grabaciones de reuniones (C4, para poder decir cuánto ocupan y quitarlas); de cada versión y cada copia, su
tamaño, su hora, el equipo que la mandó y su libreta (no la página); de cada invitación, quién invita, a qué dirección, a qué libreta y con qué papel; de cada equipo, quién está en él, con qué papel, qué libretas tiene, quién entra en cada una y su actividad de un año (nunca su nombre ni su icono); quién está conectado y cada cuánto se mueve por una libreta (C7); de cada página publicada, de qué cuenta y libreta es, su dirección y su tamaño, y su contenido solo si es para cualquiera (C8); de los ajustes compartidos, cuándo cambian y su tamaño en cuatro tramos; los registros OPAQUE (con ellos y la clave de configuración se pueden probar contraseñas sin conexión, al
ritmo de Argon2id).

También ve las credenciales de las passkeys (clave pública, id, nombre, último uso y si tienen ranura) y, al usar un equipo con
sesión, qué equipos hablan, el localizador, los mensajes de SPAKE2 y la AK envuelta.

No ve: la salida PRF (salvo que sirva una página cambiada: «Lo que la página no protege»), los 8 caracteres secretos del código
entre equipos, contraseñas ni claves de exportación, la AK, la identidad privada, las MK, las NK, el contenido de lotes,
instantáneas y adjuntos, nombres de libretas, de páginas ni de ficheros, las claves de recuperación ni los códigos (solo su HMAC, y el SHA-256 de la prueba de recuperación).

Lo que un servidor malicioso **sí** podría hacer y queda pendiente:

- **Primera vista.** Un dispositivo que se une a una libreta por primera vez se fía del dueño que firma el roster. Un
  servidor podría inventar una libreta entera (con su propia identidad de dueño) para quien se une por primera vez; lo
  evita comparar la huella del dueño fuera de banda (C7, «Compartir») o comprobarla con la identidad de la cuenta del dueño.
  Lo mismo con la identidad de una cuenta la primera vez que un dispositivo entra en ella: se comprueba que la abre la AK
  (el servidor no puede fabricar una que abra), pero no hay pin previo.
- Dejar de entregar cosas (lotes, rosters nuevos, sobres): se nota como falta de sincronización, no se puede ocultar un
  cambio de forma silenciosa a quien tiene el pin.
- Mentir en el espacio usado, en la última vez que se vio un equipo o en el `last_counter` de uno quitado.

## Pendiente

- Probar el envío real de correos por SMTP.
- Passkeys: probarlas con Windows Hello (lo hace el dueño), la vía nativa de macOS (con la app firmada y el dominio asociado), y rotar la AK al quitar una. Detrás de un proxy, los límites por IP necesitan `--trusted-proxy`.
- La pantalla de «Compartir» (C7): invitar, papeles, quitar, abandonar, traspasar y comparar huellas. Por dentro está hecho.
