# La página web de Folio: cuentas, planes, pagos y descargas

**Para quién es:** la IA (o persona) que hace la página web de Folio en **https://minealexgames.com** (`/es/folio`, `/en/folio`; Next.js
en Vercel). Es la **página principal de Folio**: descargas, actualizaciones, planes de Folio Cloud, pagos y la cuenta. No hace falta
leer nada más del repositorio para empezar.
**Fecha:** 2026-12-23. **Servidor:** `folio-cloud` 0.1.0.

**En una frase:** la persona entra en minealexgames.com **con la misma cuenta que usa en la app Folio**, y allí ve su plan, lo paga y
lo gestiona. No hay una cuenta aparte de Minealex Games.

## 0. Lee esto primero

1. **El servidor ya tiene el inicio de sesión (sección 4) y `GET /web/v1/account` (sección 5), pero aún no está publicado en
   internet:** se prueba en local (sección 10). No hay pagos ni planes. Lo marcado **[POR HACER]** es el contrato propuesto y hoy
   devuelve 404.
2. **Las cuentas son de Folio, no de la web.** La web no guarda contraseñas, no crea su propia tabla de usuarios con clave y
   no manda códigos de acceso. Usa «Iniciar sesión con Folio», como se usa «Iniciar sesión con Google».
3. **La web nunca ve notas, contraseñas ni claves.** Todo el contenido va cifrado de extremo a extremo y ni el servidor
   puede abrirlo.
4. **La web no decide quién ha pagado.** Lo decide `folio-cloud`, cuando el proveedor de pago se lo confirma.
5. **No inventes rutas, campos, precios ni planes.** Si falta algo aquí, pregúntalo.

### Qué se puede hacer ya y qué no

| Parte de la web | ¿Se puede hacer ya? |
|---|---|
| Presentación, ayuda y textos legales | Sí |
| Descargas y novedades de cada versión | Sí, con datos reales (sección 7) |
| Diseño de «Planes», «Mi cuenta» y «Licencias» con datos de mentira (secciones 5 y 6) | Sí, detrás de una capa que luego se cambie por la real |
| Iniciar sesión de verdad y «Mi cuenta» | Sí, contra un `folio-cloud` en local (sección 10); en internet, cuando se publique |
| Cobrar | No: falta la sección 6 y elegir proveedor de pago |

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
| **Folio Cloud** (`folio-cloud`) | Servidor propio en Rust con SQLite: cuentas, sincronización cifrada y, más adelante, planes. Estará en `https://api.folio.com.es` (también durante la beta cerrada); el de pruebas, en `https://cloud-dev.folio.com.es`. **Aún no están publicados** |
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
| `/{idioma}/folio/cuenta` | Correo, plan, espacio, facturas y licencias | Sí |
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

## 4. Iniciar sesión con Folio **[EXISTE HOY]**

OpenID Connect: flujo *Authorization Code* con PKCE `S256`. Es un estándar, así que **usa una biblioteca conocida** de tu
framework y no lo programes a mano.

| Dato | Valor |
|---|---|
| Emisor (*issuer*) | `https://api.folio.com.es` |
| Descubrimiento | `GET /.well-known/openid-configuration` (de aquí salen las demás direcciones) |
| Rutas | `/oauth/authorize`, `/oauth/token`, `/oauth/userinfo`, `/oauth/revoke`, `/oauth/jwks` |
| Tipo de cliente | Confidencial: `client_id` + `client_secret`, este solo en el servidor de la web |
| Permisos (*scopes*) | `openid email account:read`. `billing` y `licenses` llegarán con los pagos: hoy, si se piden, se ignoran |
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

## 5. API para la web: `/web/v1` **[HOY SOLO `GET /web/v1/account`]**

- JSON en UTF-8, con `Authorization: Bearer <access_token>`, y **siempre desde tu servidor**. No habrá CORS.
- Fechas en milisegundos UTC (acaban en `_ms`). Importes en céntimos, enteros, con su moneda. Nunca uses decimales flotantes.
- Ignora los campos que no conozcas: se podrán añadir sin cambiar la versión.

| Ruta | Qué hace | Permiso |
|---|---|---|
| `GET /web/v1/catalog` | Planes y precios a la venta | Ninguno |
| `GET /web/v1/account` **[EXISTE HOY]** | Cuenta, plan y espacio | `account:read` |
| `POST /web/v1/checkout` | Crea un pago y da la dirección a la que ir | `billing` |
| `POST /web/v1/portal` | Dirección para cambiar tarjeta, ver facturas o cancelar | `billing` |
| `GET /web/v1/licenses` | Licencias de servidor propio compradas | `licenses` |
| `GET /web/v1/activations/{código}` | Datos de un servidor que pide activarse | `licenses` |
| `POST /web/v1/activations/{código}/approve` | Aprueba esa activación con una licencia | `licenses` |

### `GET /web/v1/account` **[EXISTE HOY]**

Mientras no haya pagos, `plan.status` es siempre `none` y lo demás, `null`. `plan.id` es `free` o el plan que el dueño le haya dado a mano.

```json
{
  "id": "<uuid>",
  "email": "persona@example.org",
  "state": "ready",
  "plan": {"id": "personal", "status": "active", "renews_ms": 1800000000000, "ends_ms": null, "seats": null},
  "space": {"used_bytes": 52428800, "quota_bytes": 10737418240},
  "deletes_ms": null
}
```

- `deletes_ms`: si no es `null`, la persona ha pedido borrar su cuenta y se borrará ese día. Se cancela desde Folio.
- `plan.id`: `free`, o el de otro plan. Los crea el dueño en su panel, así que la lista no es cerrada.
- `plan.status`:

| Valor | Significa | Qué enseña la web |
|---|---|---|
| `none` | Plan gratis, sin suscripción | «Mejorar plan» |
| `active` | Al corriente de pago | «Se renueva el …» (`renews_ms`) |
| `past_due` | Falló un cobro; el proveedor lo reintenta | Aviso y botón al portal |
| `cancelled` | Cancelado, pero sigue valiendo hasta `ends_ms` | «Activo hasta el …» |

- Si `state` es `new`, enseña «Abre Folio y entra con este correo para terminar tu cuenta».

### `GET /web/v1/catalog`

```json
{
  "currency": "EUR",
  "products": [
    {
      "id": "personal", "kind": "subscription",
      "name": {"es": "Personal", "en": "Personal"},
      "quota_bytes": 10737418240,
      "prices": [
        {"id": "<id de precio>", "interval": "year", "amount_cents": 0, "per_seat": false},
        {"id": "<id de precio>", "interval": "month", "amount_cents": 0, "per_seat": false}
      ]
    },
    {
      "id": "selfhost-teams-10", "kind": "license", "major": 1, "max_editors": 10,
      "name": {"es": "Teams autoalojado, hasta 10 editores", "en": "Self-hosted Teams, up to 10 editors"},
      "prices": [{"id": "<id de precio>", "interval": null, "amount_cents": 0, "per_seat": false}]
    }
  ]
}
```

**Los precios salen siempre del catálogo.** No los escribas en el código de la web: los `0` de arriba son huecos.

Cada producto llevará también, con nombres de campo por fijar al construirlo: la descripción en los dos idiomas, los días de
historial, las funciones que incluye, si pide correo universitario, si el espacio es por editor y el precio para quien viene de una
versión anterior. **La lista de productos no es cerrada:** el dueño puede crear planes en su panel, así que muestra los que lleguen,
aunque su `id` no te suene.

**Descuentos** (los crea el dueño en su panel; campos por fijar). Cada precio podrá traer el rebajado, el anterior que se tacha, cuántos
pagos dura y hasta cuándo. Los calcula `folio-cloud`: no los calcules tú, porque la ley fija qué precio anterior se puede enseñar. Los
descuentos con código no salen en el catálogo; el código se escribe al comprar.

### Errores

```json
{"error": {"code": "already_subscribed", "message": "This account already has an active plan"}}
```

| HTTP | `code` | Qué hacer |
|---|---|---|
| 400 | `bad_request` | Es un fallo de la web: regístralo |
| 401 | `invalid_token` | Renueva el token; si no se puede, pide entrar otra vez |
| 403 | `insufficient_scope`, `reauth_required` | Pide el permiso o que vuelva a entrar |
| 404 | `not_found` | |
| 409 | `already_subscribed`, `already_activated` | Lleva al portal o a sus licencias |
| 429 | `rate_limited` | Espera lo que diga `Retry-After` |
| 5xx | `unavailable` | Reintenta con espera creciente y avisa a la persona |

Decide por `code`. `message` está en inglés y es para el registro: el texto que ve la gente lo pone la web, en español e inglés.

## 6. Comprar **[POR HACER en `folio-cloud`]**

1. En «Planes», la persona elige. Si no ha entrado, primero la sección 4.
2. Tu servidor llama a `POST /web/v1/checkout`, con una cabecera `Idempotency-Key` nueva por cada intento:

   ```json
   {"price_id": "<id de precio>", "seats": 1, "return_url": "https://minealexgames.com/es/folio/cuenta?pago=ok", "cancel_url": "https://minealexgames.com/es/folio/planes"}
   ```

   Respuesta: `{"url": "https://…", "expires_ms": 1800000000000}`.
3. Rediriges a `url`. **La tarjeta se escribe en la página del proveedor**, nunca en la web.
4. El proveedor avisa **a `folio-cloud`** (`POST /billing/webhook/{proveedor}`), que comprueba la firma y cambia el plan.
   La web no recibe ese aviso ni tiene la clave del proveedor.
5. Al volver, consulta `GET /web/v1/account` cada 2 segundos, hasta 1 minuto, mientras enseñas «Confirmando el pago…».

**Llegar a `return_url` no significa haber pagado.** Cualquiera puede escribir esa dirección. Solo vale lo que diga
`/web/v1/account`.

Cambiar de plan, tarjeta, facturas y cancelar: con `POST /web/v1/portal` (`{"return_url": "…"}` → `{"url": "…"}`).

La app abrirá la web desde «Mejorar plan». Prevé `/{idioma}/folio/planes`, y que aguante parámetros de más sin romperse.

### Licencias de servidor propio (empresas)

- Es un **pago único por versión mayor** (1.x, 2.x), no una suscripción, por tamaño: hasta 10 editores, hasta 50 o ilimitado.
- **Activación:** el servidor de la empresa enseña una dirección de la web y un código corto. El administrador abre
  `/{idioma}/folio/activar`, entra con la cuenta que compró la licencia, escribe el código, ve qué servidor lo pide y lo aprueba.
- La página tiene que enseñar los datos del servidor **antes** de aprobar y avisar de que solo se apruebe si la persona acaba
  de instalarlo. No aceptes el código directamente desde la dirección sin esa confirmación.
- **Una licencia vale para un solo servidor.** Si ya está activada en otro, aprobarla devuelve `already_activated`: di «Esta licencia
  ya está activada» y que hay que moverla desde el panel del servidor antiguo. Pedir el cambio cuando el antiguo se ha roto se hará
  desde «Licencias»; su ruta está por definir.
- Si se devuelve el pago, ese servidor se bloquea.
- Particulares y familias se lo alojan gratis, sin licencia, con 6 cuentas como máximo.

## 7. Descargas y actualizaciones **[EXISTE HOY]**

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

Propuesto y **sin confirmar**; no lo publiques como definitivo:

| Plan | Precio orientativo | Idea |
|---|---|---|
| Gratis | 0 € | Sincronización cifrada, 250-500 MiB |
| Personal | 6 €/mes anual, 8 €/mes mensual | Unos 10 GiB, copias en la nube, publicar y compartir |
| Estudiante | 3 €/mes anual | Lo mismo que Personal, con correo universitario |
| Teams | 8 € por editor/mes anual, 10 € mensual | Libretas de equipo, roles y espacio común |
| Teams autoalojado | Desde 200 €, pago único | Ver la sección 6 |

En ese borrador, los dispositivos son ilimitados y quien solo lee no paga. Las funciones de la columna «Idea» **no están todas
hechas**: no las anuncies como disponibles sin preguntarlo.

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

- `FOLIO_MODE=mock`: devuelve los JSON de este documento. Que se puedan ver todos los estados: sin plan, activo, pago fallido,
  cancelado, cuenta `new`, error y servidor caído.
- `FOLIO_MODE=live`: la API real, cuando exista.

**Contra el servidor real, en tu PC.** Desde el repositorio de Folio (hace falta Rust):

```powershell
pwsh -NoProfile -File ./x.ps1 run -p folio-cloud -- --dev --data-dir $env:TEMP\folio-web
pwsh -NoProfile -File ./x.ps1 run -p folio-cloud -- admin web add web http://localhost:3000/api/folio/auth/callback --data-dir $env:TEMP\folio-web
```

El segundo comando, con el primero en marcha, escribe `FOLIO_CLIENT_ID` y `FOLIO_CLIENT_SECRET`. El emisor es
`http://localhost:23650`, escrito así: con `127.0.0.1` no coincide. Los códigos no se envían por correo; se leen en
`http://localhost:23650/dev/last-code?email=<correo>`.

El modo `mock` no debe poder activarse en producción. Variables previstas: `FOLIO_ISSUER`, `FOLIO_CLIENT_ID`,
`FOLIO_CLIENT_SECRET`, `FOLIO_REDIRECT_URI`.

## 11. Pendiente de decidir

| Qué | Quién |
|---|---|
| Proveedor de pago: Stripe (el IVA lo lleva el dueño) o un vendedor legal como Paddle o Lemon Squeezy (lo llevan ellos) | Dueño, con su gestoría |
| Planes y precios definitivos; precio de las licencias de 50 editores e ilimitada | Dueño |
| Condiciones de uso, privacidad, reembolsos y desistimiento | Dueño |
| Fase C9 (pagos): el resto de la sección 5 y la sección 6 | Proyecto Folio |

**Este contrato puede cambiar al construirlo.** Cuando esté hecho, este documento se actualizará, se quitará
**[POR HACER]** y será la referencia.

## Referencias

- OpenID Connect Core: https://openid.net/specs/openid-connect-core-1_0.html
- OAuth 2.0, buenas prácticas de seguridad (RFC 9700): https://www.rfc-editor.org/rfc/rfc9700
- PKCE (RFC 7636): https://www.rfc-editor.org/rfc/rfc7636
- Activación con código corto (RFC 8628): https://www.rfc-editor.org/rfc/rfc8628
- API de versiones de GitHub: https://docs.github.com/en/rest/releases/releases
- En el repositorio de Folio: `docs/ACTUALIZACIONES.md`, `docs/PLAN_FOLIO_CLOUD.md` (§§ 7.9 y 9) y `docs/FOLIO_CLOUD_CRIPTO.md`.
