# Folio Cloud: el panel de administración (C3d)

Lo que el servidor le da a la página del panel, y quién hace qué. Aspecto y textos: la maqueta aprobada, `crates/ui/mockup/admin/`
(solo la edición «Folio», sin planes, suscripciones ni licencias: eso es C4 y C9). Plan: `PLAN_FOLIO_CLOUD.md`, 7.8.

## Piezas (`crates/cloud-server/src/admin/`)

| Fichero | Qué |
|---|---|
| `mod.rs` | Dirección y puerto propios, rutas, cookie, comprobación de origen y anfitrión, estado del panel |
| `auth.rs` | Primer administrador (código de la terminal), passkeys, sesiones, «confirma que eres tú» |
| `people.rs` | Invitaciones, registro abierto, cuentas, límites, suspender, borrar |
| `db.rs` | Las tablas del panel (esquema 6) |
| `health.rs` | Errores agrupados, disco, correo y avisos al administrador |
| `backup.rs` | Copias del servidor: hacer, comprobar, guardar las últimas N, restaurar |
| `../web/admin/` | `index.html`, `admin.css`, `admin.js`, `es.js`, `en.js`, y las fuentes |

## Reglas

- **Con `folio-cloud public`** (2026-12-23) se entra con contraseña y solo desde la red de casa, con el asistente del servidor propio
  (`FOLIO_CLOUD_PROPIO.md`). Lo de la passkey, el código de la terminal y Caddy que sigue es la forma con opciones.
- **Puerto aparte**, por defecto `127.0.0.1:23651`; no se abre a internet salvo que se configure (`--admin-listen`, `--admin-url`).
  Con el valor de fábrica se entra desde el propio servidor o con un túnel SSH (`http://localhost:23651`; en Windows, `tools/windows/cloud-panel.ps1`).
- **Desde la red de casa** (`deploy/docker`): `FOLIO_PANEL_DOMAIN` le da un nombre con HTTPS, que la passkey necesita, y Caddy solo deja pasar
  direcciones privadas. Las passkeys van atadas a esa dirección: con el nombre puesto, `localhost` deja de valer.
- El primer administrador se crea en la terminal: `folio-cloud admin create <correo> --data-dir …` escribe un código (15 minutos, 5
  intentos). El mismo comando sirve si se pierden todas las passkeys.
- Solo se entra con passkey. La sesión va en una cookie `HttpOnly`, `SameSite=Strict`, y dura 12 horas sin usarla. Lo que la página pide sola (`X-Folio-Alone`) no la alarga.
- **Confirmar:** lo que borra o no se puede deshacer pide otra vez la passkey. Cada confirmación vale para **una** acción y 2 minutos.
- Toda petición comprueba el anfitrión (`Host`); las que cambian algo, también `Origin` y que el cuerpo sea JSON.
- Nada de títulos ni contenido, ni quién comparte con quién. Las libretas salen por orden («Libreta 1»), sin su id.
- Todo cambio queda en el registro, con quién lo hizo.

## Rutas (JSON; horas en milisegundos UTC; tamaños en bytes)

Los errores son `{"code": "…", "message": "…"}`: 401 `signed_out`, 403 `confirm` (falta confirmar con la passkey), 403 `origin`,
404 `gone`, 409 `conflict`, 429 `wait`, 400 `bad`, 500 `internal`. La página enseña textos suyos según `code`, nunca `message`.

| Ruta | Pide | Da |
|---|---|---|
| `GET /api/state` (sin sesión) | | `{signed_in, email, host, has_admin}`; `email` nulo sin sesión |
| `POST /api/first/code` (sin sesión) | `{code}` | `{setup, email, options}`; 400 `wrong_code`, 410 `code_gone` |
| `POST /api/first/ask` (sin sesión) | `{}` | `{}`; el código sale en el registro. `409 no_admin` si no hay administrador |
| `POST /api/first/finish` (sin sesión) | `{setup, credential, label}` | `{}` y la cookie |
| `POST /api/login/start` (sin sesión) | `{}` | `{challenge, options}` |
| `POST /api/login/finish` (sin sesión) | `{challenge, credential}` | `{}` y la cookie; 401 `refused` |
| `POST /api/logout` | `{}` | `{}` |
| `POST /api/confirm/start`, `/finish` | como `login` | `{}`: la siguiente acción que lo pida pasa |
| `GET /api/passkeys` | | `{passkeys: [{id, label, created, last_used, current}]}` |
| `POST /api/passkeys/start` **confirma** | `{}` | `{setup, options}` |
| `POST /api/passkeys/finish` | `{setup, credential, label}` | `{}` |
| `DELETE /api/passkeys/{id}` **confirma** | | `{}`; la última no se puede quitar (409) |
| `GET /api/overview` | | ver abajo |
| `GET /api/invites` | | `{open, invites: [{id, email, at, state, account}]}`; `state`: `sent`, `failed`, `accepted`, `expired`; `account` es el id de la cuenta o nulo; más recientes primero |
| `POST /api/invites` | `{emails: [..]}` | `{added: n, already: [correos], bad: [correos]}` |
| `POST /api/invites/{id}/resend` | `{}` | la invitación |
| `DELETE /api/invites/{id}` | | `{}`; una aceptada no se quita (409). Deshacer es volver a invitar con `{"emails":[…],"quiet":true}`: no manda otro correo |
| `PUT /api/registration` | `{open}` | `{}` |
| `GET /api/accounts` | | `{free_space, plans: {id: nombre}, accounts: [Account]}` |
| `GET /api/plans` | | `{plans: [{id, published, draft, holders, own_limit, over, deletable}], default_space}`; `over`: a cuántas deja el borrador por encima de su espacio |
| `POST /api/plans` | `Plan` | `{id}`: un plan nuevo, en borrador |
| `PUT /api/plans/{id}/draft`; `DELETE /api/plans/{id}/draft` | `Plan`; | `{}`. Un borrador no cambia nada para nadie |
| `POST /api/plans/publish` **confirma** | `{drafts: {id: Plan}}`, los que vio el administrador | `{}`; 409 si cambiaron mientras. Vale al momento para quien tenga el plan |
| `DELETE /api/plans/{id}` **confirma** | | `{}`; 409 si alguien lo tiene o es Gratis |
| `GET /api/pages` | | `{open, sealed, base, name, pages: [{id, slug, open, bytes, withdrawn, reports, texts: [{at, text, link}]}]}`: solo las que tienen avisos o están retiradas; nunca de quién son |
| `POST /api/pages/{id}/withdraw` **confirma** | | `{}`. Deja de verse y se le escribe a quien la publicó, que no puede volver a publicarla |
| `POST /api/pages/{id}/restore`; `DELETE /api/pages/{id}/reports` | | `{}`. Volver a ponerla; descartar sus avisos |
| `PUT /api/accounts/{id}/plan` **confirma** | `{plan, until}` (`until` nulo: sin fin) | `{}`; `DELETE`, también **confirma**, lo quita y vuelve a Gratis |
| `GET /api/accounts/{id}` | | `Account` y además `{grant: {plan, until}, books: [{bytes, last, shared}], attachments, devices: [Device]}` |
| `PUT /api/accounts/{id}/limit` | `{bytes}` (nulo: el de su plan) | `{}` |
| `POST /api/accounts/{id}/suspend`, `/resume`, `/undelete` | `{}` | `{}` |
| `DELETE /api/accounts/{id}` **confirma** | | `{delete_at}`: 30 días; 409 `shared` si tiene libretas compartidas sin pasar a otra persona |
| `DELETE /api/accounts/{id}/devices/{device}`; `DELETE /api/accounts/{id}/devices` (todos) | | `{}` |
| `GET /api/server` | | ver abajo |
| `POST /api/backups` | `{}` | `{}` (empieza; se sigue con `GET /api/server`); 409 si ya hay una en marcha o no hay carpeta |
| `POST /api/backups/{id}/check` | `{}` | `{ok}` |
| `GET, PUT /api/settings` | los ajustes del servidor que no son de los planes; **confirma** el correo y lo que borra | los ajustes, el disco, las copias y la versión |
| `POST /api/settings/mail-test`, `POST /api/settings/version`, `DELETE /api/settings/sessions` | como en `/api/own` | |
| `GET /api/settings/key`, `GET /api/settings/diagnostics` | la llave **confirma** | un fichero |
| `PUT /api/backups/keep` | `{n}` (7, 14 o 30); **confirma** si baja y hay copias que se borran | `{deleted}` |
| `POST /api/mail/test` | `{}` | `{ok}`: manda un correo al administrador |
| `POST /api/errors/{kind}/seen` | `{}` | `{}` |
| `GET /api/log?kind=&before=` | | `{entries: [{id, at, who, kind, action, args}], more}` de 100 en 100 |

`Account`: `{id, email, since, last, state, delete_at, devices, books, used, limit, own_limit, admin}`. `state`: `active`,
`suspended`, `deleting`. En el listado, `devices` y `books` son números. `admin`: es la del administrador; no se suspende ni se borra.
`limit` es el que vale; `own_limit` dice si es suyo. `Device`: `{id, label, last, connected}`.

`GET /api/overview`: `{checked, version, problems: [..], disk: {used, total}, backup: {configured, last, running, failed}, mail: {ok, last},
connected, accounts, suspended, near_limit, pending_invites, open}`. `problems`: `disk`, `backup`, `mail`. `mail.ok` es nulo si aún no ha
salido ninguno. «Cerca del límite» es a partir del 80 %; el disco avisa a partir del 90 %.

`GET /api/server`: `{version, disk: {attachments, notebooks, system, free, total}, backup: {configured, keep, running, progress, failed,
list: [{id, at, bytes, checked}]}, mail: {ok, last, dev}, errors: [{kind, count, first, last, accounts, detail}]}`. `progress` de 0 a 1.
`system` es lo demás que ocupa el disco. `errors[].kind`: `mail`, `too_large`, `internal`, `backup`; la página pone el título y qué hacer.

`Plan`: `{name: {es, en}, about: {es, en}, space, history_days, backups, backup_keep, backup_days, team}`; `team`: quien lo tiene paga equipos y
`space` es por persona que edita; `space` nulo es el de `--quota-bytes`.
Con lo de vender (C9): `month`, `year` (céntimos o nulo), `on_sale`, `student` y, si es una licencia de servidor propio, `license: {major, max_editors}` y
`once`. Publicar otro precio no cambia el de quien ya paga.

### Cobros (C9)

Todo en `crates/cloud-server/src/billing/` (rutas en `panel.rs`). Un servidor propio no vende nada: ahí no existen.

| Ruta | Qué |
|---|---|
| `GET`, `PUT /api/billing` | `{on, stripe, managed, page, address}`. `stripe`: `live`, `test`, `dev` (el de mentira de `--dev`) o nulo. `PUT` admite además `key`, que nunca vuelve |
| `GET`, `POST /api/discounts`, `PUT`, `DELETE /{id}`, `POST /{id}/stop` | Descuentos, con lo que hacen a cada precio (`on`). Uno que ya tiene alguien solo cambia de nombre, de fin y de cuántos |
| `GET /api/subscriptions`, `GET /api/licenses` | Quién paga (`at`: su página en Stripe), los planes dados a mano (`given`) y qué se ha vendido, con el servidor de cada licencia y la clave de firma (`key`) |
| `POST /api/licenses/{id}/free`, `/keep` | Contesta a quien pide mover una licencia. `free`, con passkey |
| `GET`, `PUT /api/schools`, `DELETE /{domain}` | Centros de estudio que no están en las listas |

- **Al poner la clave,** Folio la prueba, crea en Stripe el aviso (*webhook*) y guarda su secreto: no hay nada más que copiar. Los productos, precios, cupones y
  la página de gestión se crean solos la primera vez que hacen falta. No se puede cambiar a otra cuenta de Stripe mientras alguien pague con la primera.
- **`managed`:** Stripe es el vendedor y se ocupa del IVA (Managed Payments). Apagado, vende quien tiene la cuenta.
- **Lo que manda es lo que dice Stripe** al preguntarle; un aviso solo hace que se pregunte. Cada hora se repasa lo que no avisó.
- **Un descuento vale una vez por cuenta,** y quien está pagando reserva el suyo. El precio tachado es el más bajo de los 30 días anteriores.
- **Al acabar un plan** no se borra nada; el historial de páginas espera 30 días antes de recortarse.
- **Estudiantes:** `data/academic.txt` (todo el mundo, de JetBrains/swot, MIT; se rehace con `tools/ci/academic.py`), `data/academic-es.txt` (universidades,
  institutos y FP de España, a mano) y `data/not-academic.txt` (correo gratuito). Lo que no está espera a que el administrador diga si es un centro; vale para
  todos sus alumnos. Se comprueba cada año; sin renovarlo, el plan se detiene en vez de cobrarse.
- **Editores de un equipo:** los que se pagan. El límite lo cumple el servidor (402) al invitar y al dar permiso para editar.

Registro: `kind` es `acc`, `inv`, `srv` o `plan`. `action` y `args` (la página escribe la frase en su idioma): `invite {email}`,
`invite_resend {email}`, `invite_remove {email}`, `registration {open}`, `limit {email, bytes}` (nulo: el de su plan),
`plan_publish {names}`, `plan_delete {name}`, `plan_give {email, plan, until}`, `billing {on, managed, key}`, `discount_new`, `discount_edit`, `discount_stop`, `discount_delete {name}`, `school_yes`, `school_no {domain}`, `plan_take {email, plan}`, `license_free`, `license_keep {license}`, en un servidor propio `license_ask`, `license_release`, `license_family`, `suspend {email}`, `resume {email}`, `delete {email}`, `undelete {email}`, `deleted {email}` (pasados los 30
días), `delete_own {email}`, `keep_own {email}` y `email_own {email, from}` (los hace la propia persona, que sale en `who`), `sign_out {email, device}` (`device` nulo: todos), `backup {ok}`, `backup_check {ok}`, `keep {n}`, `mail_test {ok}`,
`passkey_add {label}`, `passkey_remove {label}`, `admin_new {email}`, `web_add {name}`, `web_remove {name}` (`who`: `terminal`), `sign_in {}`. `who` es un correo,
`terminal` o `server`.

### Quill Cloud

Módulo `crates/cloud-server/src/ink/` (`mod.rs` ajustes y gotas, `balance.rs` a quién se pregunta, `relay.rs` lo que habla con Folio, `media.rs` voz e imágenes, `panel.rs`); página en
`src/web/admin/ink.js`. Igual en el servidor de Folio y en uno propio; en el propio no hay tinta.

| Ruta | Qué hace |
|---|---|
| `GET /api/ink` | Todo: `on`, `cap` (céntimos al mes), `day` (gotas por persona y día; en un servidor propio, respuestas), proveedores con lo gastado (millonésimas de euro), modelos y los tipos de proveedor que hay. `rests`: segundos hasta que se vuelve a probar |
| `PUT /api/ink` | `{on, cap, day, pictures_day}`. Con passkey |
| `POST /api/ink/providers`, `PUT`, `DELETE …/{id}` | `{name, kind, url, place, keeps_nothing, cap, keep, keys}`. Con passkey. `keep`: claves que se quedan, por id; `keys`: nuevas. Borrar uno quita los modelos que solo dependían de él |
| `GET /api/ink/providers/{id}/models` | Se los pregunta al proveedor: también dice si la clave vale |
| `PUT /api/ink/tools/voice`, `…/picture` | Quién transcribe y quién dibuja: `{share, routes: [{provider, model, weight, each}]}`; `each`, en millonésimas de euro por minuto o por imagen. Sin rutas, no se ofrece. La calidad de una imagen va en el modelo, tras una `@`. Con passkey |
| `PUT /api/ink/models` | La lista entera, en su orden. Con passkey. Precios en millonésimas de euro por millón de tokens |

- Una clave solo se escribe. Se guarda cifrada con el secreto del servidor y el panel enseña sus cuatro últimas letras. **Cambiar la dirección de un proveedor
  olvida sus claves**: una clave no se manda a otro sitio que aquel para el que se dio.
- Fuera de la red de casa, solo `https`.
- Del error de un proveedor se registra el tipo y el estado HTTP, nunca su texto: algunos repiten la pregunta.
- Un tintero es un producto más de Planes (`pack`, gotas; `once`, precio) y las gotas al mes de un plan son su campo `drops`.

## Copias del servidor y órdenes de terminal

Con `--backup-dir`, una copia al arrancar si toca y otra cada día a `--backup-hour` (hora UTC; por defecto las 3). Cada copia es una
foto de la base de datos (`VACUUM INTO`) y los ficheros que nombra; los ficheros iguales se guardan una vez para todas. Se lee entera
antes de darla por buena. Si falla, el administrador recibe un correo. Sin `--backup-dir` no hay copias, y el panel lo dice. **`server-setup.key` no va en la copia**: sin ella no se puede
entrar con contraseña en un servidor restaurado, así que hay que guardarla aparte.

| Orden | Qué hace |
|---|---|
| `folio-cloud admin create <correo> --data-dir <d>` | Código para el primer administrador, otro más, o quien perdió sus passkeys |
| `folio-cloud admin accounts --data-dir <d>` | Las cuentas, su estado y su espacio |
| `folio-cloud backup check [<copia>] --backup-dir <c>` | Leer una copia entera |
| `folio-cloud backup restore [<copia>] --backup-dir <c> --data-dir <vacía>` | Restaurar; nunca sobre datos |

## Decisiones tomadas al programarlo (el dueño puede cambiarlas)

- **Registro cerrado** en un servidor de verdad, abierto con `--dev`. A quien no está invitado se le contesta lo mismo que a los demás;
  solo lo sabe quien abre su correo («no tienes invitación»). Las invitaciones caducan a los 14 días (confirmado por el dueño).
- **Borrar una cuenta** (dueño, 2026-12-22): antes su dueño tiene que pasar a otra persona cada libreta que comparte; mientras tenga
  alguna, no se puede borrar. Luego se suspende 30 días y se borran sus datos y sus libretas, solo del servidor: las copias de los
  equipos se quedan. Queda una fila sin correo ni claves privadas, solo con las públicas, para que los demás puedan
  seguir comprobando lo que esa persona escribió en libretas de otros.
- El espacio de cada cuenta cuenta solo sus libretas, no las que le comparten.
- Se ven los nombres de los equipos (confirmado por el dueño). El registro de cambios se guarda un año.
- Puede haber varios administradores.
