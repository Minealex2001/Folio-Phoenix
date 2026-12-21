# Folio Cloud: cuentas y claves (fase C3a)

Qué claves hay, cómo se guardan y se reparten, con qué formato y qué puede ver el servidor. El plan está en
`docs/PLAN_FOLIO_CLOUD.md` (§ 6); el sellado de lotes, instantáneas y adjuntos (C2a) sigue igual y está en
`crates/cloud-proto/src/seal.rs`. Nada de esto ha tenido revisión externa (decisión del dueño): cada pieza es una llamada a
una primitiva conocida con etiquetas fijas, sin construcciones propias.

Código: `crates/cloud-proto/src/{crypto,opaque,account,recovery,roster,api}.rs` (formatos, sin E/S),
`crates/cloud-server/src/{account,mail,setup_key}.rs` (servidor), `crates/sync/src/{account,secrets,device,engine}.rs`
(dispositivo).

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
| `lettre` | 0.11.26 | SMTP con STARTTLS para los códigos (servidor; sin probar contra un servidor real) | https://docs.rs/lettre/0.11.26 |

`opaque-ke` 4 es de la generación anterior de RustCrypto: trae `curve25519-dalek` 4, `sha2` 0.10, `argon2` 0.5 y
`rand_core` 0.6 (con `OsRng`); conviven con las versiones nuevas del resto de Folio. Pruebas con vectores oficiales:
RFC 9180 A.2.1 (HPKE), RFC 8032 prueba 1 (Ed25519), RFC 5869 A.1 (HKDF). Todos los analizadores tienen pruebas con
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
envueltas con algo que él no tiene (la clave de exportación de OPAQUE, la clave de recuperación o la clave privada de un
miembro).

## Entrar: código por correo

- `POST /auth/email/start {email}` manda un código de 8 cifras (válido 10 minutos, `--code-ttl-secs`). El servidor guarda
  solo HMAC-SHA256(clave de códigos, correo ‖ 0 ‖ código); la clave de códigos está en el fichero de configuración (abajo),
  no en la base de datos. Límites: 5 intentos por código (después hay que pedir otro), 5 códigos por correo y hora
  (`--codes-per-email`), 30 por IP y hora (`--codes-per-ip`); se responde igual exista o no la cuenta.
- `POST /auth/email/verify {email, code, device, label, device_key}` da una sesión (90 días, se renueva al usarla, se puede
  revocar: `POST /auth/logout`, `DELETE /devices/{id}`) y dice si la cuenta es `new` o `ready`. **El código nunca da
  claves**: con una cuenta `ready` la sesión no puede leer ni escribir libretas hasta que el dispositivo demuestre la AK
  (contraseña o clave de recuperación).
- Con `--dev` el servidor no manda correos: `GET /dev/last-code?email=` devuelve el último código (solo en ese modo).
  Sin `--dev` hace falta `--smtp-host` y `--mail-from` (`--smtp-user`, `--smtp-password-file`, `--smtp-port`): STARTTLS
  con `lettre`. El envío real **no se ha probado**.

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
  entrada limitados por registro: tras 5 fallos seguidos, bloqueo de 15 minutos que se dobla con cada fallo (hasta 24 h).
- Sustituir un registro ya existente, cambiar las ranuras de la cuenta o las de un miembro exige haber demostrado la AK o la
  contraseña en los últimos 10 minutos con esa sesión (`POST /account/reauth` con la prueba de la AK, o un login OPAQUE).
- La clave de exportación (64 bytes) de OPAQUE nunca sale del dispositivo; de ella sale la clave que envuelve la ranura.

## Ranuras (la AK y las MK envueltas)

Formato de envoltura (`crypto::wrap`): `1` (versión) ‖ nonce (24) ‖ XChaCha20-Poly1305(clave, nonce, secreto de 32 bytes,
AD). Total 73 bytes.

- AD de toda ranura: `folio-cloud/slot/v1\0` ‖ propósito ‖ `\0` ‖ tipo ‖ `\0` ‖ dueño, con propósito `account-key` o
  `member-key`, tipo `opaque` o `recovery` y dueño `acct:<cuenta>` o `nb:<libreta>:<cuenta>`. Una ranura no se puede mover
  a otra cuenta, a otro propósito ni a otro tipo.
- Ranura OPAQUE: clave = HKDF-SHA256(IKM = clave de exportación, sal `folio-cloud/opaque-wrap/v1`, info = propósito ‖ `\0` ‖
  dueño).
- Ranura de recuperación: clave = HKDF-SHA256(IKM = los 19 bytes de la clave de recuperación, sal
  `folio-cloud/recovery-wrap/v1`, info = propósito ‖ `\0` ‖ dueño).
- Clave de recuperación: 19 bytes al azar + 1 byte de comprobación (primer byte de SHA-256(`folio-recovery-v1` ‖ bytes)),
  en base32 de Crockford, 8 grupos de 4 (`XXXX-XXXX-…`); se acepta en minúsculas y con o sin guiones. Es el mismo formato
  que la clave de recuperación de las libretas locales (una prueba lo comprueba). Se puede saltar al crear la cuenta: sin
  ella, olvidar la contraseña pierde los datos.

## Crear la cuenta

1. Código → sesión (`state = new`).
2. Registro OPAQUE de la cuenta (obligatorio).
3. El dispositivo genera la AK y la identidad, y sube `PUT /account/setup`: identidad pública, identidad privada sellada,
   ranuras (OPAQUE y, si se quiere, recuperación), la lista de dispositivos firmada (versión 1, este dispositivo) y la
   prueba de la AK.
   - Identidad sellada: X25519 privada ‖ semilla Ed25519 (64 bytes) envueltas con HKDF-SHA256(AK, sal
     `folio-cloud/account-key/v1`, info `identity` ‖ cuenta) y AD `folio-cloud/identity/v1\0` ‖ cuenta. Al abrirla se
     comprueba que sus públicas son las que publica el servidor.
   - Prueba de la AK: HKDF-SHA256(AK, misma sal, info `proof` ‖ cuenta); el servidor guarda su SHA-256. Sirve para
     `reauth` sin revelar nada de la AK.
   - Huella de la identidad (para comparar a mano, C7): los 8 primeros bytes de SHA-256(`folio-cloud/fingerprint/v1` ‖
     X25519 ‖ Ed25519), en hexadecimal.

## Entrar en otro dispositivo

Código → sesión → login OPAQUE (o la clave de recuperación) → `GET /account/keys` → abrir la ranura → abrir la identidad →
comprobar la lista de dispositivos con la clave Ed25519 de la identidad → si el dispositivo no está, añadirse y volver a
firmar (`PUT /account/devices`, versión + 1; el servidor solo acepta la versión siguiente). Si el dispositivo ya conocía la
cuenta (`account.json`), la identidad tiene que ser la misma. Con la clave de recuperación se puede poner una contraseña
nueva (`Account::reset_password`: `reauth` con la AK, registro OPAQUE nuevo y ranura nueva).

Lista de dispositivos: CBOR `Signed { body, signer, sig }`, con `body` = CBOR `{account, version, devices: [{id, ed25519,
added_ms}]}` y `sig` = Ed25519(identidad, `folio-cloud/device-list/v1\0` ‖ body), comprobada con `verify_strict`. Máximo
64 KiB y 256 dispositivos.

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

## Roster firmado

- CBOR `Signed` con `body` = `{notebook, version, owner, own_password, epochs: [{epoch, from_seq, key_check}], members:
  [{account, identity {x25519, ed25519}, member_key?, roles: [{from_epoch, role?}]}]}` y firma Ed25519 de la identidad del
  dueño sobre `folio-cloud/roster/v1\0` ‖ body. Máximo 512 KiB, 1024 miembros, 4096 épocas; épocas desde 1 sin huecos.
- Cada dispositivo fija el dueño la primera vez que ve la libreta (kv `local.sync.owner`, del dispositivo: cuenta, clave
  Ed25519 y versión) y rechaza después un roster sin firmar, firmado por otra clave o con una versión menor. Si el dueño
  es esta misma cuenta, su clave tiene que ser la de la identidad abierta con la AK. Un traspaso de propiedad lo firma el
  dueño anterior y el servidor guarda la cadena (`roster_handovers`); está en el formato, sin flujo en la app todavía.
- También se fijan las versiones de las listas de dispositivos de los miembros (`local.sync.devices.<cuenta>`): el servidor
  no puede devolver una más vieja.
- El rol se comprueba **por época**: un lote se acepta solo si lo firma un dispositivo de la lista firmada de una cuenta que
  podía escribir en la época del lote y si su número de lote cae dentro de la ventana de esa época (antes del `from_seq` de
  la siguiente). Así los cambios de un miembro quitado hechos cuando era miembro siguen valiendo, y los que intente meter
  después con la clave vieja se rechazan aunque el servidor los guarde. Las instantáneas se importan con los escritores de
  todas las épocas hasta la suya; los adjuntos, de cualquier miembro de su época. En el almacén, `crdt_import_with` con
  `ImportAuth::Writers` comprueba además a los autores de cada cambio.

## Qué ve el servidor y qué no

Ve: correos, ids de cuentas, dispositivos, libretas y miembros; claves públicas (identidades, dispositivos, MK); los
rosters y listas de dispositivos (firmados, en claro: quién es miembro de qué, con qué rol y desde qué época); tamaños
(rellenados por tramos), horas y número de lotes; IP de las conexiones; si una libreta tiene contraseña propia; los
registros OPAQUE (con ellos y la clave de configuración se pueden probar contraseñas sin conexión, al ritmo de Argon2id).

No ve: contraseñas ni claves de exportación, la AK, la identidad privada, las MK, las NK, el contenido de lotes,
instantáneas y adjuntos, nombres de páginas ni de ficheros, las claves de recuperación ni los códigos (solo su HMAC).

Lo que un servidor malicioso **sí** podría hacer y queda pendiente:

- **Primera vista.** Un dispositivo que se une a una libreta por primera vez se fía del dueño que firma el roster. Un
  servidor podría inventar una libreta entera (con su propia identidad de dueño) para quien se une por primera vez; lo
  evita comparar la huella del dueño fuera de banda (C7, «Compartir») o comprobarla con la identidad de la cuenta del dueño.
  Lo mismo con la identidad de una cuenta la primera vez que un dispositivo entra en ella: se comprueba que la abre la AK
  (el servidor no puede fabricar una que abra), pero no hay pin previo.
- Dejar de entregar cosas (lotes, rosters nuevos, sobres): se nota como falta de sincronización, no se puede ocultar un
  cambio de forma silenciosa a quien tiene el pin.
- Revocar un dispositivo (`DELETE /devices/{id}`) quita su sesión; volver a firmar la lista sin él lo hace un dispositivo
  de la cuenta. Los lotes de un dispositivo que ya no está en la lista dejan de verificarse para quien se une después si no
  están ya en una instantánea.

## Pendiente (fuera de C3a)

- Passkeys y PRF (C3b), añadir un dispositivo con un código desde otro (PAKE, C3c), TLS delante del servidor (C3d), el envío
  real de correos, pantallas en la app.
- Añadir miembros a una libreta con contraseña propia (necesita que el invitado cree su MK: invitaciones, C7) y restablecer
  la contraseña de una libreta con su clave de recuperación.
- Traspaso de propiedad desde la app (el formato y el servidor ya lo admiten).
