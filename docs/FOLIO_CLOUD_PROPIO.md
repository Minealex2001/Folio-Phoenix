# Servidor propio de Folio Cloud: contrato

Decidido por el dueño el 2026-12-23. Maqueta aprobada: `crates/ui/mockup/autoalojar/` (`NOTAS.md`). Un solo contenedor que se
arranca sin rellenar nada; lo demás se hace en el navegador. El servidor público de Folio es el mismo
con otra palabra, `public` (al final de este documento).

## Arrancar

`folio-cloud home` = la edición «servidor propio». Valores de partida: `--data-dir /data`, `--backup-dir /copias`, Folio en
`0.0.0.0:23650` y el panel en `0.0.0.0:23651`. Admite las demás opciones, para pruebas. No hace falta `--smtp-*` ni `--public-url`.

Si arranca como `root` (lo normal en Docker), hace suyas las carpetas de datos y copias y suelta los privilegios antes de abrir ningún puerto.

## Sin Docker

El mismo programa como servicio del sistema (dueño, 2026-12-22; `crates/cloud-server/src/install/`). Cada versión Beta y Estable lleva `folio-cloud-linux-amd64.tar.gz`,
`-arm64` y `folio-cloud-windows-x64.zip`, con Folio en el navegador dentro.

- **Windows:** descomprimir y abrir `folio-cloud.exe` con doble clic. Windows pide permiso, se instala y se abre el panel. Servicio `FolioCloud`, con una
  cuenta propia que solo escribe en sus carpetas; datos en `%ProgramData%\Folio Cloud`, que nadie más puede leer. Abre el cortafuegos solo en redes privadas.
- **Linux con systemd:** `sudo ./folio-cloud install`. Datos en `/var/lib/folio-cloud`, copias en `/var/backups/folio-cloud`. Deja de ser `root` al arrancar y ve el
  sistema en solo lectura.
- `--data-dir` y `--backup-dir` eligen otras carpetas y se recuerdan. Volver a instalar es actualizar. `folio-cloud uninstall` no borra los datos.
- Contraseña olvidada: `folio-cloud home password`, como administrador. El panel lo dice.
- El túnel de Cloudflare necesita `cloudflared` al lado o en el PATH: va incluido en Linux; en Windows hay que instalarlo aparte.

Se prueba instalándolo de verdad en la CI: `tools/ci/cloud-service.sh` y `tools/ci/cloud-service.ps1`.

## Panel

Las mismas reglas que `docs/FOLIO_CLOUD_PANEL.md` (JSON, `Origin`, `HttpOnly`, tabla `ROUTES`), con estas diferencias:

- `Host`: se admite `localhost`, una dirección IP o el nombre propio del servidor. Otro nombre se rechaza: una página de internet que
  resuelva a la IP de casa no puede hablar con el panel.
- Hasta que hay contraseña, el asistente solo contesta a direcciones de la red de casa.
- Lo que en el servidor de Folio pide usar otra vez la passkey (`403 confirm`) aquí pide la contraseña.
- Una contraseña equivocada cinco veces hace esperar un minuto (`429 wait`), y se dobla cada vez hasta una hora.

`GET /api/state` añade `edition` (`"folio"` o `"own"`), `ready` (hay contraseña y el asistente acabó), `password` (hay contraseña) y `restarting` (contesta todavía, pero va a volver a arrancar).
En `"folio"` las rutas `/api/own/…` contestan 404.

| Ruta | Acceso | Qué hace |
|---|---|---|
| `POST /api/own/password` `{password}` | abierta, solo sin contraseña | La primera contraseña (10 caracteres o más) y abre sesión |
| `GET /api/own/restorable` | abierta, solo sin contraseña | `{list: [{id, at, bytes, checked}]}`, de la carpeta de copias |
| `POST /api/own/restore` `{id, key, without_key}` | abierta, solo sin contraseña | Restaura esa copia y vuelve a arrancar: `{restarting: true}`. `key`: el fichero de la llave, en hexadecimal; `409 need_key` si hace falta y `wrong_key` si no es la suya. `without_key`: sin ella las contraseñas de cifrado de las cuentas dejan de valer; se entra con la clave de recuperación |
| `POST /api/own/forgot` | abierta, solo desde casa | Escribe un código en el registro (15 min, 5 intentos) |
| `POST /api/own/forgot/finish` `{code, password}` | abierta, solo desde casa | Cambia la contraseña y cierra las demás sesiones |
| `POST /api/own/login` `{password}` | abierta | Abre sesión. `401 refused` |
| `POST /api/own/confirm` `{password}` | sesión | Vale para la siguiente acción que lo pida, dos minutos |
| `POST /api/own/change-password` `{old, password}` | sesión | Cierra las demás sesiones |
| `DELETE /api/own/sessions` | sesión | Cierra las demás sesiones. `{closed: n}` |
| `GET /api/own` | sesión | Todo lo de abajo |
| `PUT /api/own` `{…}` | sesión | Cambia solo los campos que lleva. Contesta como el `GET`, con `restarting` |
| `POST /api/own/finish` | sesión | Acaba el asistente (`ready`) |
| `POST /api/own/check-address` `{way, domain}` | sesión | `{name, reach, cert, wait}`: `true`, `false` o `null` (no se ha llegado a mirar). Con `domain` pide el certificado de verdad: hasta un minuto. Con `tunnel` añade `tunnel`: está conectado |
| `POST /api/own/cloudflare/look` `{domain}` | sesión | ¿Está ese nombre en Cloudflare? `{cloudflare, zone, shallow, program, token_page}`; `cloudflare: null` si no se ha podido mirar |
| `POST /api/own/cloudflare` `{by, domain, token, replace}` | sesión, y confirmación con `replace` | Lo prepara todo en Cloudflare (`by`: `tunnel` o `direct`). Sin `token`, el guardado. Contesta como el `GET`, con `restarting`, o `{there: {type, content}}` si el nombre ya apunta a otro sitio: no se ha tocado nada |
| `DELETE /api/own/cloudflare` | sesión | Deja de llevarlo Folio y quita lo que hizo |
| `DELETE /api/own/cloudflare/left` | sesión | Quita el aviso de lo que quedó en Cloudflare |
| `POST /api/own/mail-test` `{mail, to}` | sesión | Prueba esos datos sin guardarlos. `{ok, detail}` |
| `POST /api/own/version` | sesión | Mira ahora si hay versión nueva; contesta como el `GET`. `state`: `new`, `ok`, `none` (nada publicado en su canal) o `failed`. `502 offline` o `bad_list` |
| `GET /api/own/key` | sesión, con confirmación (menos en el asistente) | La llave del servidor, como fichero `folio-server.key` |
| `GET /api/own/diagnostics` | sesión | Fichero de texto sin nombres, correos ni direcciones |
| `GET /api/own/license` | sesión | Para quién es: `state` (`family`, `good`, `stopped`), `why`, `license`, `editors`, `who`, `days_left`, `asking`. Con un código pendiente, pregunta a Folio |
| `POST`, `DELETE /api/own/license/ask` | sesión | Pide un código para activar, o lo deja. `409 not_ready`, `502 offline` |
| `POST /api/own/license/check` | sesión | Pregunta ahora a Folio |
| `POST /api/own/license/release` | sesión, con confirmación | Suelta la licencia: el servidor se para |
| `POST /api/own/license/family` | sesión | Vuelve a uso familiar. `409 too_many` si no caben |
| `GET /api/own/codes` | sesión | Sin correo: `{codes: [{email, code, until}]}`, los que hay que dar a mano |

`GET /api/own`:

```json
{
  "settings": {
    "name": "Casa",
    "way": "home", "domain": "",
    "space_max": 500000000000, "per_person": 50000000000, "file_max": 2000000000, "warn_at": 80,
    "history_days": 30, "books": true, "log_days": 90,
    "backup": {"on": true, "every": "day", "hour": 4, "keep": 14, "check": "week"},
    "invite_days": 14,
    "mail": {"on": false, "host": "", "port": 587, "user": "", "from": "", "has_password": false},
    "alerts": {"disk": true, "backup": true, "version": true, "login": true, "to": "none", "url": ""},
    "versions": true, "session_hours": 12, "lang": "es", "tz": 60
  },
  "disk": {"total": 4000000000000, "free": 2800000000000, "folio": 86000000000},
  "backup": {"folder": true, "same_disk": false, "last": 1798048162000, "bytes": 84000000000},
  "address": {"url": "192.168.1.20:23650", "connect": "192.168.1.20:23650#K7QM-…", "fingerprint": "K7QM-…", "cert_until": null,
    "cloudflare": {"by": null, "has_token": false, "ip": null, "problem": null, "left": []}},
  "sessions": 2, "seats": 6, "people": 3, "key_saved": true,
  "version": {"current": "1.0.0", "latest": null, "checked": null, "state": null}
}
```

- `seats`: nulo en una empresa (`docs/FOLIO_CLOUD_LICENCIAS.md`).
- `key_saved`: la llave se ha descargado alguna vez; mientras no, el panel lo recuerda.
- `way`: `home` (certificado propio y huella), `domain` (certificado de Let's Encrypt), `proxy` (HTTP; el certificado lo pone el proxy) o
  `tunnel` (el túnel que prepara Folio; no se puede poner con el `PUT`).
- `per_person` y `file_max`: `null` es sin límite. `history_days: 0`: siempre. `tz`: minutos sobre UTC, los pone el navegador.
- `alerts.to`: `none`, `mail`, `ntfy` o `webhook`; con los dos últimos, `url`.
- Con `alerts.to: mail`, los avisos van a la dirección de `mail.from`.
- `mail.password` se puede escribir y no se lee nunca.
- Resend es SMTP con `smtp.resend.com`, puerto 587 y usuario `resend`: el panel solo pide la clave de API y el remitente.
- Cambiar `way`, `domain` o `mail` vuelve a arrancar el servidor por dentro (un par de segundos): la respuesta lleva
  `restarting: true` y la página espera a que `/api/state` conteste con `restarting: false`. Con una copia haciéndose, `409 conflict`.
- Bajar `backup.keep` cuando se borrarían copias, `history_days`, o apagar `books`, pide confirmación.

## HTTPS y la huella

La clave TLS sale de `server-setup.key`: la misma llave da siempre la misma huella (SHA-256 de la clave pública, 80 bits, `cloud-proto/src/pin.rs`).
En el puerto de Folio todo va por HTTPS; sin cifrar solo contesta al propio equipo (la comprobación de Docker). El certificado de Let's Encrypt
se pide por ese mismo puerto (TLS-ALPN-01), así que basta con llevar a él el 443 del router. Se renueva solo cuando le quedan 30 días.

## Con Cloudflare

Decidido por el dueño el 2026-12-23: quien no quiera un túnel sigue teniendo «Desde cualquier sitio» con un nombre, quien quiera
un túnel lo tiene, y Folio detecta solo que el dominio está en Cloudflare y lo configura. Código: `home/cloudflare.rs` y `home/tunnel.rs`.

- **Detectar:** al escribir el nombre, el servidor pregunta por DNS sobre HTTPS (`cloudflare-dns.com`) los servidores de nombres de su
  dominio. Solo sale el nombre. Si no son de Cloudflare, o no se puede mirar, todo es como siempre.
- **Token:** lo crea la persona. Zona › DNS › Editar y Zona › Zona › Leer (el enlace del panel los trae puestos) y, para el túnel, Cuenta ›
  Cloudflare Tunnel › Editar, que hay que añadir a mano porque Cloudflare no lo admite en ese enlace. Se guarda en la base de datos, como la contraseña del
  correo (también va en las copias del servidor), y no se lee nunca.
- **Con un túnel** (`way: tunnel`): Folio crea el túnel y el registro, y tiene en marcha `cloudflared` como proceso hijo: lo vuelve a arrancar si se
  cae y lo para al parar. El túnel solo lleva al puerto de Folio, nunca al del panel, y el panel rechaza lo que venga por él.
  Quién llama se lee de `CF-Connecting-IP`, y solo en las conexiones del propio equipo.
  En casa el puerto 23650 sigue contestando por HTTPS con la huella, como con `way: home` (con `proxy`, no).
  El nombre tiene que ser el dominio o uno de un solo nivel (`folio.ejemplo.org`): el certificado gratuito de Cloudflare no cubre más.
  Cloudflare limita el tamaño de lo que se sube por él (100 MB en los planes Free y Pro).
- **Directo a casa** (`way: domain`): el nombre apunta a la IP pública de casa, sin pasar por Cloudflare. Se mira cada 5 minutos (`1.1.1.1/cdn-cgi/trace`) y
  solo se cambia si es otra. En el router, el 443 al 23650; el certificado, de Let's Encrypt. Con una IP compartida (CGNAT), Folio lo dice y propone el túnel.
- **Lo que ya había:** si el nombre apunta a otro sitio, no se cambia sin preguntar. Lo que hace Folio lleva su marca en el comentario del registro, y
  solo cambia o quita lo que la lleva.
- **Al cambiar de nombre o de forma**, quita lo suyo. Si no puede porque el token ya no vale, el panel dice qué queda.
- `cloudflare.problem`: `cf_token`, `cf_need_dns`, `cf_need_tunnel`, `cf_gone`, `cf_other` (el registro ya no es de Folio), `cf_shared` (CGNAT) o `cf_down` (el
  túnel no arranca).
- La imagen de Docker trae `cloudflared`, con versión y suma fijas (`deploy/docker/Dockerfile`). Fuera de Docker se busca en el PATH o con `--cloudflared <fichero>`; si no está, el panel no ofrece el túnel.

## Lo que no hace

- Elegir si se guarda el audio de reuniones para todos (lo decide cada libreta) ni compartir entre cuentas (C7).

- Que el servidor lea una libreta: igual que siempre, no tiene con qué.
- Más de 6 personas sin licencia: es el límite de la edición gratuita, y lo cumple el servidor.

## Cómo lo encuentra Folio

`folio_sync::find` (Ajustes › Folio Cloud › Servidor › Propio; maqueta aprobada `crates/ui/mockup/instalar/`):

- **Buscar:** Folio llama al puerto 23650 de los 254 vecinos de la red de casa y se queda con los que contestan como Folio Cloud. No sale de esa red.
- **Escribir:** basta `192.168.1.2`. También vale la dirección del panel copiada del navegador, y la entera con `#código`, que ya no pregunta.
- **Confirmar:** la primera vez enseña el código (la huella) para compararlo con el del panel. Se guarda con la dirección y se comprueba siempre.
  Hasta entonces solo se pregunta `GET /status`, sin mandar nada de la persona.
- Un nombre de internet se comprueba con su certificado y no lleva código.

## El servidor público de Folio

`folio-cloud public` (imagen `--target public`): el mismo asistente, la misma contraseña y el mismo HTTPS. Cambia esto:

- `edition: "folio"`: tiene planes, invitaciones, registro abierto y personas sin límite (`seats: null`).
- `per_person`, `history_days` y `books` no se admiten: los dicen los planes.
- El panel contesta solo a direcciones de la red de casa. Cambiar el correo y publicar planes piden la contraseña otra vez.
- Con el nombre `api.folio.com.es`, las passkeys de las cuentas son de `folio.com.es`.
- Una carpeta de datos de una edición no arranca con la otra.

La forma anterior (`deploy/docker/compose.yml`, con opciones, Caddy y passkey en el panel) sigue funcionando.
