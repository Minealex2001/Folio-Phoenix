# La página web de Folio: cuentas, planes, pagos y descargas

**Para quién es:** la IA (o persona) que hace la página web de Folio en **https://minealexgames.com** (`/es/folio`, `/en/folio`; Next.js
en Vercel). Es la **página principal de Folio**: descargas, actualizaciones, planes de Folio Cloud, pagos y la cuenta. No hace falta
leer nada más del repositorio para empezar. **Tu encargo, por pasos y con lo que cumple cada uno, está en la sección 12.**
**Fecha:** 2026-12-25 (fase C9, pagos: hecha en el servidor). **Servidor:** `folio-cloud` 0.1.0.

**En una frase:** la persona entra en minealexgames.com **con la misma cuenta que usa en la app Folio**, y allí ve su plan, lo paga y
lo gestiona. No hay una cuenta aparte de Minealex Games.

## 0. Lee esto primero

1. **Marcas.** **[HECHO]**: el servidor ya lo hace. Desde el 2026-12-25 está hecho todo, también la activación de licencias.
2. **Las cuentas son de Folio, no de la web.** La web no guarda contraseñas, no crea su propia tabla de usuarios con clave y
   no manda códigos de acceso. Usa «Iniciar sesión con Folio», como se usa «Iniciar sesión con Google».
3. **La web nunca ve notas, contraseñas ni claves.** Todo el contenido va cifrado de extremo a extremo y ni el servidor
   puede abrirlo.
4. **La web no decide quién ha pagado ni cuánto cuesta nada.** Lo decide `folio-cloud`. La web no usa la API de Stripe, no tiene ninguna
   clave de Stripe y no recibe sus avisos.
5. **No inventes rutas, campos, precios, planes ni funciones.** Si falta algo aquí, pregúntalo.

## 1. Las piezas

```text
 Navegador ──► minealexgames.com ──(servidor a servidor)──► folio-cloud ◄── avisos firmados ── Proveedor de pago
     │                                                              ▲
     └── entra en su cuenta en la página de Folio ──────────────────┤
                                                                    │
 Folio (Windows, macOS, Linux) ── sincroniza y pregunta su plan ─────┘
```

| Pieza | Qué es |
|---|---|
| **Folio** | La app de notas. Funciona entera sin cuenta |
| **Folio Cloud** (`folio-cloud`) | Servidor propio en Rust con SQLite: cuentas, sincronización cifrada, planes y pagos. El definitivo estará en `https://api.folio.com.es`, **aún sin publicar**; el de pruebas es `https://cloud-dev.folio.com.es`. Para la web en desarrollo, el de tu PC (sección 10) |
| **Página web de Folio** | Lo que vas a hacer tú, en `https://minealexgames.com/{es,en}/folio` |
| **Folio web** | La app Folio en el navegador. Es **otro proyecto**; no la hagas ni la mezcles con esta web |

Las llamadas a `folio-cloud` se hacen desde **la parte de servidor de Next.js** (*route handlers*, *server actions* o componentes de
servidor), nunca desde componentes de cliente: ahí van el secreto de cliente y los tokens.

**Páginas previstas** (los nombres son una propuesta; adáptalos a los que ya tenga la web):

| Página | Qué es | Sesión |
|---|---|---|
| `/{idioma}/folio` | Presentación | No |
| `/{idioma}/folio/descargas` | Descargas y novedades (sección 7) | No |
| `/{idioma}/folio/planes` | Planes y precios, del catálogo | No; para comprar, sí |
| `/{idioma}/folio/cuenta` | Correo, plan, espacio, facturas, estudiante y licencias | Sí |
| `/{idioma}/folio/activar` | Aprobar un servidor de empresa | Sí |
| `/api/folio/auth/callback` | Vuelta del inicio de sesión | – |

## 2. Cómo es una cuenta de Folio

- Se identifica con un **UUID** que no cambia. **Enlaza siempre por ese id, nunca por el correo.**
- Tiene un correo (en minúsculas y único), contraseña de cifrado, clave de recuperación opcional y passkeys opcionales.
- **Estados:** `new` (solo se ha confirmado el correo) y `ready` (ya tiene sus claves). **Las claves se crean en la app**,
  nunca en la web. Una cuenta `new` puede existir y pagar; al entrar en Folio por primera vez, la app pide crear la contraseña.
- **La contraseña de cifrado no es una contraseña web.** De ella salen las claves de las notas. El servidor no la conoce ni la
  puede restablecer. La web no debe pedirla **jamás**, ni ofrecer «¿Has olvidado tu contraseña?». Si alguien la pierde, se
  recupera desde Folio, con su clave de recuperación, una passkey o un equipo que tenga la sesión abierta.
- **Las passkeys están atadas a `folio.com.es`.** No funcionan en páginas de `minealexgames.com`. Es una de las razones
  de que el inicio de sesión ocurra en una página de Folio y no en un formulario tuyo.

**Con qué se entra en la web:** correo con código o passkey, a elegir. La contraseña no se usa para entrar en la web, porque es la que
abre las notas. Es la misma cuenta en todos los casos.

## 3. La API que existe hoy

Es la API de la **app**, no de la web. Se explica para que no la uses por error.

- Base en desarrollo: `http://127.0.0.1:23650`. Producción prevista: `https://api.folio.com.es`.
- Los cuerpos son **CBOR con un byte de versión delante** (`0x01`), no JSON. Con JSON responde 400.
- Los errores sí son JSON: `{"reject": null, "message": "missing session"}`.
- Sesión: `Authorization: Bearer <token>`. El token es opaco y caduca tras 90 días sin uso.
- **No hay CORS:** el JavaScript de otra web no puede llamarla.

| Ruta | Para qué | ¿La web? |
|---|---|---|
| `GET /status` | Estado del servicio. JSON y sin sesión | **Sí**, desde tu servidor |
| `POST /auth/email/start`, `/auth/email/verify` | Código de 8 cifras por correo; `verify` da de alta un **dispositivo** con su clave Ed25519 | **No** |
| `/auth/passkey/*`, `/auth/desktop*` | Passkeys de la app | **No** |
| `/opaque/*`, `/account/*`, `/devices*`, `/link*` | Contraseña de cifrado, claves, dispositivos y recuperación | **No** |
| `/notebooks*`, `/blobs/*`, `/ws` | Libretas y sincronización cifrada | **No** |

Respuesta real de `GET /status`:

```json
{"service":"folio-cloud","version":"0.1.0","proto_major":1,"proto_minor":2,"dev":true,"passkeys":true,"connections":0,"rss_bytes":21557248}
```

**Por qué la web no debe entrar con `/auth/email/verify`,** aunque técnicamente pudiera:

- la web aparecería como un equipo más en la lista de dispositivos de la persona;
- su token daría acceso a **toda** la API de la cuenta, incluido borrar libretas de la nube. Si alguien atacara la web, se
  llevaría eso;
- la gente se acostumbraría a escribir sus códigos de Folio en otro dominio, que es justo lo que hace el phishing.

## 4. Iniciar sesión con Folio **[HECHO]**

OpenID Connect: flujo *Authorization Code* con PKCE `S256`. Es un estándar, así que **usa una biblioteca conocida** de tu
framework y no lo programes a mano.

| Dato | Valor |
|---|---|
| Emisor (*issuer*) | `https://api.folio.com.es` |
| Descubrimiento | `GET /.well-known/openid-configuration` (de aquí salen las demás direcciones) |
| Rutas | `/oauth/authorize`, `/oauth/token`, `/oauth/userinfo`, `/oauth/revoke`, `/oauth/jwks` |
| Tipo de cliente | Confidencial: `client_id` + `client_secret`, este solo en el servidor de la web |
| Permisos (*scopes*) | `openid email account:read billing licenses`. La respuesta dice en `scope` los que ha dado: un servidor sin actualizar no da los dos últimos |
| Firma del `id_token` | `ES256` (la dice el descubrimiento). Si configuras las rutas a mano en Auth.js, pon `id_token_signed_response_alg: "ES256"` en `client` |
| Autenticación en `/oauth/token` | `client_secret_basic` o `client_secret_post` |
| Idioma de la página | `ui_locales=es` o `ui_locales=en`; si falta, el del navegador |
| `client_id` y `client_secret` | Los da el dueño con `folio-cloud admin web add` |
| Dirección de vuelta | `https://minealexgames.com/api/folio/auth/callback` (exacta y registrada antes; en desarrollo, `http://localhost:3000/api/folio/auth/callback`) |

**Pasos:**

1. La persona pulsa «Iniciar sesión con Folio». Tu servidor genera `state`, `nonce` y el verificador PKCE, los guarda en una
   cookie temporal y redirige a `/oauth/authorize`.
2. **En la página de Folio** entra con passkey o con un código al correo. Si no tenía cuenta, la página le pregunta y la crea en
   estado `new`. Durante la beta, solo quien tenga invitación.
3. Folio vuelve a tu dirección con `code`, `state` e `iss` (RFC 9207). Si algo falla o la persona cancela, con `error`
   (`access_denied`, `invalid_request`, `invalid_scope`…): enseña «No se ha podido entrar» y el botón otra vez.
4. Tu servidor comprueba `state` y cambia el código por los tokens en `/oauth/token`. Tiene 60 segundos y vale una vez.
5. Valida el `id_token` (firma, `iss`, `aud`, `exp`, `nonce`) y abre **su propia sesión** con una cookie
   `HttpOnly; Secure; SameSite=Lax`.

Contenido del `id_token`:

```json
{"iss":"https://api.folio.com.es","sub":"<uuid de la cuenta>","aud":"<client_id>","email":"persona@example.org","email_verified":true,"nonce":"…","auth_time":0,"iat":0,"exp":0}
```

- `sub` es el id de la cuenta. Es lo único que la web necesita guardar para reconocer a alguien.
- El token de acceso dura 1 hora y se renueva con un *refresh token* que **cambia en cada uso**: guarda siempre el último. Usar uno
  viejo pasados 30 segundos cierra la sesión, porque parece robado. La sesión acaba a los 30 días sin renovarse y, como mucho, a
  los 90 días de entrar. Los dos se quedan **en tu servidor**, nunca en `localStorage` ni en el JavaScript de la página.
- Esos tokens **solo valen para `/web/v1/*`**. No abren libretas, dispositivos ni claves.
- Cerrar sesión: borra tu sesión y llama a `/oauth/revoke`. No cierra Folio en los equipos de la persona.

## 5. API para la web: `/web/v1`

- JSON en UTF-8, con `Authorization: Bearer <access_token>`, y **siempre desde tu servidor**. No habrá CORS.
- Fechas en milisegundos UTC (acaban en `_ms`). Importes en céntimos, enteros, con su moneda. Nunca uses decimales flotantes.
- Ignora los campos que no conozcas: se podrán añadir sin cambiar la versión.

| Ruta | Qué hace | Permiso | Estado |
|---|---|---|---|
| `GET /web/v1/catalog` | Planes, licencias y precios a la venta | Ninguno | **[HECHO]** |
| `GET /web/v1/account` | Cuenta, plan y espacio | `account:read` | **[HECHO]** |
| `POST /web/v1/quote` | Cuánto saldría, también con un código de descuento | `billing` | **[HECHO]** |
| `POST /web/v1/checkout` | Crea un pago y da la dirección a la que ir | `billing` | **[HECHO]** |
| `POST /web/v1/portal` | Dirección para cambiar de plan o de tarjeta, ver facturas o cancelar | `billing` | **[HECHO]** |
| `POST /web/v1/student/start`, `/student/verify` | Comprobar el correo de estudiante | `billing` | **[HECHO]** |
| `GET /web/v1/licenses` | Licencias de servidor propio compradas | `licenses` | **[HECHO]** |
| `GET /web/v1/activations/{código}` | Datos de un servidor que pide activarse | `licenses` | **[HECHO]** |
| `POST /web/v1/activations/{código}/approve` | Aprueba esa activación con una licencia | `licenses` | **[HECHO]** |
| `POST /web/v1/licenses/{id}/move` | Pide mover una licencia cuyo servidor ya no funciona | `licenses` | **[HECHO]** |

### `GET /web/v1/account`

```json
{
  "id": "<uuid>",
  "email": "persona@example.org",
  "state": "ready",
  "plan": {
    "id": "personal", "name": {"es": "Personal", "en": "Personal"}, "status": "active", "given": false,
    "renews_ms": 1800000000000, "ends_ms": null, "seats": null,
    "price": {"amount_cents": 0, "currency": "EUR", "interval": "year"}
  },
  "space": {"used_bytes": 52428800, "quota_bytes": 10737418240},
  "student": {"email": "persona@universidad.example", "until_ms": 1800000000000, "pending": false},
  "billing": true,
  "ink": {"month": 500, "month_left": 312, "bought": 1000, "renews_ms": 1800000000000},
  "deletes_ms": null
}
```

- `deletes_ms`: si no es `null`, la persona ha pedido borrar su cuenta y se borrará ese día. Se cancela desde Folio. Mientras, no puede comprar.
- `plan.id`: `free`, o el de otro plan. Los crea el dueño en su panel, así que **la lista no es cerrada**: enseña `name`, no el `id`.
- `plan.price`: lo que paga **esta** persona en su próxima renovación, por editor si `seats` no es `null`. Puede no ser el del catálogo.
- `plan.given`: el plan se lo dio el dueño y no se paga. No hay portal ni renovación. Si acaba, `ends_ms`.
- `ink` **[NUEVO]**: gotas de Quill Cloud. `month` son las que da el plan cada mes, `month_left` las que quedan (se renuevan en `renews_ms` y no se acumulan)
  y `bought` las compradas en tinteros, que no caducan. Si es `null`, no hay Quill Cloud: no enseñes nada de tinta. Folio trae aquí a quien se queda sin gotas.
- `billing`: hay algo que ver en el portal (tiene o ha tenido un pago). Si es `false`, no enseñes «Facturas y pago».
- `plan.status`:

| Valor | Significa | Qué enseña la web |
|---|---|---|
| `none` | Plan gratis, o uno dado a mano | «Mejorar plan» |
| `active` | Al corriente de pago | «Se renueva el …» (`renews_ms`) |
| `past_due` | Falló un cobro; se reintenta y el plan sigue mientras tanto | Aviso y botón al portal |
| `cancelled` | Cancelado, pero sigue valiendo hasta `ends_ms` | «Activo hasta el …» y botón para recuperarlo (portal) |

- Al acabar un plan, la cuenta pasa a Gratis. **No se borra nada:** si ocupa más de lo que cabe, deja de subir cambios nuevos y se puede bajar todo.
- Si `state` es `new`, enseña «Abre Folio y entra con este correo para terminar tu cuenta».

### `GET /web/v1/catalog` **[HECHO]**

Sin sesión. Guárdalo en caché 5 minutos. Mientras no se pueda comprar, `on` es `false`: enseña los planes sin botón de comprar.

```json
{
  "on": true,
  "currency": "EUR",
  "products": [
    {
      "id": "personal", "kind": "plan",
      "name": {"es": "Personal", "en": "Personal"},
      "about": {"es": "Sitio de sobra, copias y compartir.", "en": "Plenty of space, backups and sharing."},
      "quota_bytes": 10737418240, "history_days": 180,
      "backups": {"keep": 7, "lock_days": 14},
      "publish": true, "ink_drops": 500, "team": false, "student": false, "per_seat": false,
      "prices": [
        {"id": "<id de precio>", "interval": "year", "amount_cents": 0, "tax_included": true,
         "offer": {"amount_cents": 0, "was_cents": 0, "percent": 20, "payments": 1, "until_ms": 1800000000000}},
        {"id": "<id de precio>", "interval": "month", "amount_cents": 0, "tax_included": true, "offer": null}
      ]
    },
    {
      "id": "selfhost-teams-10", "kind": "license", "major": 1, "max_editors": 10,
      "name": {"es": "Teams autoalojado, hasta 10 editores", "en": "Self-hosted Teams, up to 10 editors"},
      "about": {"es": "En vuestro propio servidor.", "en": "On your own server."},
      "prices": [{"id": "<id de precio>", "interval": null, "amount_cents": 0, "tax_included": true, "offer": null}]
    },
    {
      "id": "<id>", "kind": "ink", "drops": 1000,
      "name": {"es": "1.000 gotas", "en": "1,000 drops"},
      "about": {"es": "Para preguntar más a Quill.", "en": "To ask Quill more."},
      "prices": [{"id": "<id de precio>", "interval": null, "amount_cents": 0, "tax_included": true, "offer": null}]
    }
  ]
}
```

**Los precios salen siempre del catálogo.** No los escribas en el código de la web: los `0` de arriba son huecos.

- El primero es siempre el plan Gratis (`free`), con `prices` vacío. Los demás llegan en el orden en que hay que enseñarlos.
- `kind`: `plan` (suscripción), `license` (pago único) o `ink` **[NUEVO]** (un tintero: pago único, tantas veces como se quiera, con `drops` gotas). Ignora los tipos que no conozcas. `max_editors: null` es «sin límite».
- Un tintero se compra igual que una licencia: `quote` y `checkout` con su `price_id`, sin `seats`. Al volver, mira `ink.bought` en la cuenta. Enséñalos aparte
  de los planes («Tinta para Quill»), y solo si `ink` no es `null` en la cuenta de quien mira.
- `ink_drops`: gotas de Quill Cloud al mes, por editor en un plan `per_seat`. Con `0`, no digas nada de tinta en ese plan.
- Con `per_seat`, el precio y `quota_bytes` son **por persona que edita**. Quien solo lee no cuenta.
- `student`: solo lo compra quien ha comprobado su correo de estudiante.
- Lo que incluye cada plan se pinta con sus campos (`quota_bytes`, `history_days`, `backups`, `publish`, `team`), con textos fijos de la web. **No
  anuncies nada más.** Sin límite de equipos en todos los planes.
- **`offer`** es la rebaja que se anuncia. La calcula el servidor: **no calcules tú ni el precio, ni el tachado, ni el porcentaje**, porque la ley fija
  qué precio anterior se puede enseñar.
  - `amount_cents`: lo que se paga. `was_cents`: el que se tacha. `percent`: lo que se anuncia. Estos dos pueden ser `null`: entonces enseña solo el
    precio, sin tachar nada ni llamarlo rebaja.
  - `payments`: cuántos pagos dura (`null`: todos). Si no son todos, di lo que cuesta después: «Luego, … al año».
- Los descuentos con código no salen en el catálogo.

### `POST /web/v1/quote` **[HECHO]**

Para comprobar un código o enseñar el total antes de ir a pagar: `{"price_id": "…", "seats": 3, "code": "ABCD-EFGH"}` (`seats` y `code` son opcionales).

```json
{"amount_cents": 0, "normal_cents": 0, "payments": 1, "seats": 3, "currency": "EUR", "tax_included": true}
```

`amount_cents` es el total de hoy y `normal_cents`, el total sin descuento, el de después si `payments` no es `null`. Un código que no vale da `409 code_invalid`.

**Pídelo siempre en el resumen, haya código o no.** Cada descuento vale una vez por cuenta: quien ya lo usó no paga la oferta del catálogo, y solo `quote`
lo sabe. Si otro descuento sale mejor que el del código, cuenta ese.

### Errores

```json
{"error": {"code": "already_subscribed", "message": "This account already has an active plan"}}
```

| HTTP | `code` | Qué hacer |
|---|---|---|
| 400 | `bad_request` | Es un fallo de la web: regístralo |
| 401 | `invalid_token` | Renueva el token; si no se puede, pide entrar otra vez |
| 403 | `insufficient_scope` | Vuelve a la sección 4 pidiendo el permiso que falta |
| 404 | `not_found` | |
| 409 | `already_subscribed` | Ya paga un plan: llévala al portal para cambiarlo |
| 409 | `code_invalid` | «Ese código no vale.» Deja seguir sin él |
| 409 | `student_required` | Llévala a comprobar su correo de estudiante |
| 409 | `not_academic`, `student_used`, `wrong_code` | Sección 6, «Estudiante» |
| 409 | `not_for_sale` | El precio ha cambiado: vuelve a pedir el catálogo |
| 409 | `deleting` | La cuenta se está borrando: se cancela desde Folio |
| 409 | `nothing_to_manage` | No hay pagos que gestionar |
| 409 | `billing_off` | Todavía no se puede comprar |
| 409 | `already_activated` | La licencia ya está en otro servidor (C10) |
| 429 | `rate_limited` | Espera lo que diga `Retry-After` |
| 5xx | `unavailable` u otro | Reintenta con espera creciente y avisa a la persona |

Decide por `code`. `message` está en inglés y es para el registro: el texto que ve la gente lo pone la web, en español e inglés.

## 6. Comprar **[HECHO]**

Cobra Stripe, en su propia página. Puede salir como vendedor «Link», que es de Stripe y se ocupa del IVA; lo decide el dueño en el servidor y
**a la web no le cambia nada**.

1. En «Planes», la persona elige. Si no ha entrado, primero la sección 4, y al volver sigue donde estaba.
2. Tu servidor llama a `POST /web/v1/checkout`, con una cabecera `Idempotency-Key` nueva (un UUID) por cada intento; al reintentar el mismo, la misma:

   ```json
   {"price_id": "<id de precio>", "seats": 1, "code": null, "lang": "es",
    "return_url": "https://minealexgames.com/es/folio/cuenta?pago=ok", "cancel_url": "https://minealexgames.com/es/folio/planes"}
   ```

   Respuesta: `{"url": "https://…", "expires_ms": 1800000000000}`. `return_url` y `cancel_url` tienen que ser del mismo origen que la dirección de
   vuelta registrada en la sección 4; si no, `bad_request`.
3. Rediriges a `url` (303). **La tarjeta se escribe en la página de Stripe**, nunca en la web.
4. Stripe avisa **a `folio-cloud`**, que comprueba la firma y cambia el plan. La web no interviene.
5. Al volver, consulta `GET /web/v1/account` (o `GET /web/v1/licenses`) cada 2 segundos, hasta 1 minuto, mientras enseñas «Confirmando el pago…». Si se
   acaba el minuto: «Está tardando más de lo normal. Te llegará un correo». No digas que ha fallado.

**Llegar a `return_url` no significa haber pagado.** Cualquiera puede escribir esa dirección. Solo vale lo que diga la API.

**Antes de pagar,** junto al botón: el total con impuestos, cada cuánto se cobra y que se renueva solo hasta cancelarlo. Con un plan `team`,
elegir cuántas personas editan (mínimo 1).

### Gestionar el plan

`POST /web/v1/portal` con `{"return_url": "…", "lang": "es", "to": null}` → `{"url": "…"}`. `to` lleva directo a una parte: `"plan"` (cambiar de plan
o de número de editores), `"card"` (tarjeta) o `"cancel"` (cancelar); `null`, la portada con las facturas. La dirección dura poco: pídela al pulsar,
nunca antes. Cancelar tiene que verse tan fácil como comprar.

### Estudiante

Está en «Mi cuenta» y también al elegir un plan con `student`:

1. `POST /web/v1/student/start` con `{"email": "…", "lang": "es"}` → `{}`. Folio manda un código a ese correo. `409 not_academic`: «Ese correo no es de
   un centro de estudios» (Gmail y parecidos). `409 student_used`: «Ese correo ya lo usa otra cuenta».
2. `POST /web/v1/student/verify` con `{"code": "12345678"}` → `{"until_ms": 1800000000000, "pending": false}`. `409 wrong_code` si no vale; tras 5
   intentos hay que pedir otro.
3. Con `"pending": true` (y `until_ms: null`), el correo es suyo, pero Folio no conoce ese centro y lo mira una persona: «Estamos comprobando tu centro. Te
   avisamos por correo.» Se ve también en `student.pending` de la cuenta. Hasta entonces no puede comprar el plan de estudiante.

**Vale para cualquier estudiante,** no solo universitarios: universidades de todo el mundo, y universidades, institutos y FP de España. Escribe «tu correo de
estudiante» o «el correo de tu centro», nunca «universitario».

Vale un año. Cuando falten 30 días, enseña «Vuelve a comprobar tu correo». Si no lo hace, el plan **no se renueva** (queda `cancelled`, sin cobrar más); si lo
comprueba antes de `ends_ms`, sigue solo. Este correo no cambia el de la cuenta. Es la única vez que la web pide un código, y es de este correo, no de entrar.

### Licencias de servidor propio (empresas)

- Es un **pago único por versión mayor** (1.x, 2.x), no una suscripción, por tamaño: hasta 10 editores, hasta 50 o ilimitado.
- Se compra igual (`checkout` con su precio). Una cuenta puede tener varias, y no tiene que ver con su plan.
- `GET /web/v1/licenses` **[HECHO]**:

  ```json
  {"licenses": [{"id": "<uuid>", "product": "selfhost-teams-10", "name": {"es": "…", "en": "…"}, "major": 1, "max_editors": 10,
                 "status": "unused", "bought_ms": 0, "server": null, "move_asked": false}]}
  ```

  `status`: `unused` (sin activar), `active`, `moving` (soltada de su servidor, se puede activar en otro) o `refunded` (devuelta: ya no vale). `server`:
  `{"name": "…", "since_ms": 0}` si está activa.
- **Activación [HECHO]:** el servidor de la empresa enseña una dirección de la web y un código corto.
  El administrador abre `/{idioma}/folio/activar`, entra con la cuenta que compró la licencia, escribe el código, ve qué servidor lo pide y lo aprueba.
  - `GET /web/v1/activations/{código}` → `{"server": {"name": "…", "version": "1.0.0"}, "asked_ms": 0, "expires_ms": 0, "licenses": ["<uuid>"]}`: las que le valen.
  - `POST …/approve` con `{"license_id": "<uuid>"}` → `{}`. Errores: `404 gone` (el código no existe, caducó a los 15 minutos o ya se usó),
    `409 already_activated` (la licencia está en otro servidor) y `409 bad_license` (devuelta, o de una versión anterior).
  - El código se admite con guion o sin él, en mayúsculas o minúsculas. Si `licenses` viene vacía: «Ninguna de tus licencias vale aquí», con enlace a comprar.
  - La página tiene que enseñar los datos del servidor **antes** de aprobar y avisar de que solo se apruebe si la persona acaba
    de instalarlo. No aceptes el código directamente desde la dirección sin esa confirmación.
- **Una licencia vale para un solo servidor.** Para moverla, se suelta desde el panel del servidor antiguo (Ajustes › Licencia › Mover). Si ese servidor ya no
  funciona, ofrece «Pedir el cambio»: `POST /web/v1/licenses/{id}/move` → `{}`; `move_asked` pasa a `true` hasta que Folio lo aprueba y `status` a `moving`.
- Si se devuelve el pago, ese servidor se bloquea.
- Particulares y familias se lo alojan gratis, sin licencia, con 6 cuentas como máximo.

## 7. Descargas y actualizaciones **[HECHO]**

- **La web enseña y enlaza; los ficheros están en GitHub Releases** del repositorio público `Minealex2001/Folio-Phoenix`.
- **La app se actualiza sola** desde un índice firmado en GitHub. Solo acepta descargas de GitHub y comprueba la firma, así que
  **la web no participa en la actualización**. No copies los instaladores a la web ni cambies de sitio el índice: las apps ya
  instaladas dejarían de actualizarse.
- **Canales:** `nightly` (pruebas, se instala aparte), `beta` y `stable`. Hoy solo hay publicada una Nightly. Enseña cada canal
  solo si tiene versión, y recomienda el más estable que haya.

**De dónde sacar los datos,** sin sesión:

`GET https://api.github.com/repos/Minealex2001/Folio-Phoenix/releases`

- Pídelo desde el servidor y guárdalo en caché (unos 10 minutos): GitHub limita las peticiones sin cuenta.
- Ignora la versión con etiqueta `update-index` y los borradores. `body` trae las notas en Markdown: límpialas antes de pintarlas.
- **No escribas nombres de fichero a mano**, porque llevan la versión. Reconócelos por el final:

| Sistema | Fichero que ofrecer |
|---|---|
| Windows (x64) | `-windows-x64-setup.exe` |
| macOS (Apple Silicon) | `-macos-arm64.dmg` (no el `.app.zip`, que es del actualizador) |
| Linux (x64) | `-linux-x86_64.AppImage` |
| Comprobación | `SHA256SUMS` |

- Puede faltar algún sistema en una versión recién salida: enseña los que haya y no des un enlace roto.
- Los instaladores **todavía no llevan firma de Windows ni de Apple**, así que el sistema avisará al abrirlos. Dilo en la página, sin
  pedir que se desactive ninguna protección.

## 8. Reglas de producto que la web debe respetar

Decidido por el dueño:

- Se paga el servicio (espacio, nube, equipos), **no la app**. La app entera es gratis y funciona sin cuenta.
- **En el móvil no se vende nada.** Las apps de móvil no enlazarán a la web de pago.
- La beta cerrada será por **invitación**, con 1 GB por cuenta y sin pagos.
- Las cuentas antiguas de la web de Minealex Games y del Folio anterior ya no existen. No hay nada que migrar.

- **Planes, precios, espacio y textos salen del catálogo.** Los pone el dueño en su panel: en la web no hay ninguno escrito, ni de ejemplo en
  producción.
- Los dispositivos son ilimitados en todos los planes, y quien solo lee o es invitado no paga.
- Nada de letra pequeña ni de trucos: el precio total con impuestos, cuándo se renueva y cómo cancelar, siempre a la vista. Sin cuentas atrás
  falsas ni casillas marcadas de antemano.

## 9. Seguridad: obligatorio

- Secretos (`client_secret`, clave de la sesión) solo en variables de entorno del servidor. Nunca en el repositorio, en el
  navegador ni en el registro.
- Nada de tokens, códigos ni correos en direcciones, analítica o registros.
- Protección CSRF en todo lo que cambie algo, `state` y PKCE en el inicio de sesión, y HTTPS siempre.
- Tras entrar, redirige solo a rutas propias: nunca a una dirección que llegue en un parámetro.
- Política de seguridad de contenido (CSP) estricta en «Mi cuenta» y «Activar», sin scripts de terceros.
- Guarda lo mínimo: el `sub` y la sesión. Plan, correo y espacio se piden a Folio cada vez (como mucho, 1 minuto en memoria).
- Botones de borrar cuenta: **todavía no**. Se añadirá con su ruta, 30 días de margen y pidiendo entrar otra vez.

## 10. Cómo trabajar mientras falta el servidor

Pon todo lo de Folio detrás de **un solo módulo** con dos versiones, elegidas por una variable de entorno:

- `FOLIO_MODE=mock`: devuelve los JSON de este documento, con precios inventados. Que se puedan ver todos los estados: sin plan, activo, dado a mano,
  pago fallido, cancelado, cuenta `new`, borrándose, con oferta, con `on: false`, cada error de la tabla y servidor caído.
- `FOLIO_MODE=live`: la API real.

**Contra el servidor real, en tu PC.** Desde el repositorio de Folio (hace falta Rust):

```powershell
pwsh -NoProfile -File ./x.ps1 run -p folio-cloud -- --dev --data-dir $env:TEMP\folio-web
pwsh -NoProfile -File ./x.ps1 run -p folio-cloud -- admin web add web http://localhost:3000/api/folio/auth/callback --data-dir $env:TEMP\folio-web
```

Con `--dev`, los pagos los hace un Stripe de mentira que va dentro del servidor **[HECHO]**: `checkout` lleva a una página con «Pagar», «Cancelar» y «Que falle», el
portal deja además cancelar, renovar o cambiar, y se puede recorrer todo sin cuenta de Stripe. El segundo comando, con el primero en marcha, escribe `FOLIO_CLIENT_ID` y `FOLIO_CLIENT_SECRET`. El emisor es
`http://localhost:23650`, escrito así: con `127.0.0.1` no coincide. Los códigos no se envían por correo; se leen en
`http://localhost:23650/dev/last-code?email=<correo>`.

El modo `mock` no debe poder activarse en producción. Variables previstas: `FOLIO_ISSUER`, `FOLIO_CLIENT_ID`,
`FOLIO_CLIENT_SECRET`, `FOLIO_REDIRECT_URI`.

## 11. Pendiente de decidir (dueño)

| Qué | Mientras tanto |
|---|---|
| Quién figura como vendedor: Stripe (se ocupa del IVA) o el dueño | A la web no le afecta |
| Planes y precios definitivos | Salen del catálogo |
| Condiciones de uso, privacidad, reembolsos y desistimiento | Páginas con el hueco hecho y «Pendiente». **No escribas tú textos legales.** No se puede cobrar sin ellas |

## 12. Tu encargo

Haz los pasos en orden. Cada uno se puede entregar por separado. Lee antes el código que ya tiene la web y sigue su diseño, sus componentes y su manera de
traducir: esto es una sección más de minealexgames.com, no una web nueva. Todo en español e inglés, y usable a 360 px de ancho y con teclado.

**Paso 1 · El módulo de Folio.** Un solo módulo de servidor (por ejemplo, `lib/folio/`) con los tipos de la sección 5, los modos `mock` y `live`, los errores por
`code` y una caché corta. Ninguna pantalla llama a la API por su cuenta.
- [ ] Con `FOLIO_MODE=mock` en producción, la compilación o el arranque falla.
- [ ] Un campo desconocido o un plan con un `id` nuevo no rompe nada.

**Paso 2 · Descargas** (sección 7). Es lo único que hoy funciona de verdad en internet: puede salir ya.
- [ ] Detecta el sistema y ofrece su instalador, con los demás a un clic. En un teléfono no ofrece ningún instalador.
- [ ] Si GitHub no responde, enseña la última lista guardada o un enlace a las versiones, nunca una página rota.

**Paso 3 · Entrar** (sección 4), con una biblioteca de OpenID Connect.
- [ ] `state`, `nonce` y PKCE comprobados; tokens solo en el servidor; el *refresh token* nuevo se guarda en cada uso, también con dos peticiones a la vez.
- [ ] Tras entrar se vuelve a donde se estaba, y solo a rutas propias.
- [ ] Cancelar en la página de Folio deja un mensaje claro, no un error.

**Paso 4 · Planes.** Las tarjetas del catálogo, con «Al mes / Al año», la oferta y lo que incluye cada uno; aparte, «En tu propio servidor», con las licencias
y que para particulares es gratis.
- [ ] No hay ningún precio, nombre de plan ni espacio escrito en el código.
- [ ] Se ve bien con 1 plan y con 8, sin precio mensual, con `on: false` y con el catálogo caído.
- [ ] Quien ya tiene plan ve cuál es el suyo, y su botón dice «Cambiar» y va al portal.

**Paso 5 · Mi cuenta.** Correo, plan y su estado, espacio, estudiante, licencias, facturas y pago, y cerrar sesión. Sin botón de borrar cuenta: se dice que se
hace en Folio, en Ajustes › Folio Cloud.
- [ ] Cada estado de la tabla de `plan.status` tiene su aspecto, también `given` y `deletes_ms`.

**Paso 6 · Comprar y gestionar** (sección 6): resumen antes de pagar, código de descuento, ida a Stripe, «Confirmando el pago…», portal y estudiante.
- [ ] Pulsar dos veces no crea dos pagos (misma `Idempotency-Key`).
- [ ] Escribir a mano la dirección de vuelta no enseña que se ha pagado.
- [ ] Volver atrás desde Stripe deja la página lista para intentarlo otra vez.

**Paso 7 · Activar un servidor**, sin enlazar, con datos de mentira.

**Pruebas:** automáticas del módulo (errores, renovación del token) y un recorrido de principio a fin en `mock`: entrar, comprar, volver, ver el plan y
cancelar. Después, el mismo recorrido contra `folio-cloud --dev` (sección 10).

**Al entregar, di:** qué pasos están, qué se ha probado y cómo, qué has tenido que suponer y qué falta aquí. **No hagas:** textos legales, precios, un formulario
de tarjeta, claves de Stripe, analítica en «Mi cuenta», ni nada para vender en la app del móvil.

## Referencias

- OpenID Connect Core: https://openid.net/specs/openid-connect-core-1_0.html
- OAuth 2.0, buenas prácticas de seguridad (RFC 9700): https://www.rfc-editor.org/rfc/rfc9700
- PKCE (RFC 7636): https://www.rfc-editor.org/rfc/rfc7636
- Activación con código corto (RFC 8628): https://www.rfc-editor.org/rfc/rfc8628
- API de versiones de GitHub: https://docs.github.com/en/rest/releases/releases
- En el repositorio de Folio: `docs/ACTUALIZACIONES.md`, `docs/PLAN_FOLIO_CLOUD.md` (§§ 7.9 y 9) y `docs/FOLIO_CLOUD_CRIPTO.md`.
