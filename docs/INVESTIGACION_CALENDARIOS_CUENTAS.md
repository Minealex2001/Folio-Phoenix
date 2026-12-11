# Investigación: calendarios con inicio de sesión (Google, Microsoft, iCloud, CalDAV)

Fecha: 2026-12-11. Estado: investigación, sin código. Nada de esto está implementado.

Método: solo documentación oficial (Google, Microsoft, Apple), RFC/IETF y páginas de crates.io. Cada afirmación
lleva su URL. Cuando un dato **no** está en una fuente oficial legible, se dice («no verificado») y no se rellena de
memoria. No se envió ningún dato del proyecto en las peticiones (solo URLs de documentación públicas).

Lo que hay hoy en el repositorio (leído de los ficheros, no de internet):

- `crates/core/src/calendar/provider.rs`: trait `CalendarProvider` con `id`, `label`, `validate(config)`,
  `fetch(&Source) -> Fetched` (lectura completa de la fuente, bloqueante), `writable()` y `push(&Source, &ExternalItem)`
  (por defecto devuelve «solo lectura»). `Registry` guarda `Arc<dyn CalendarProvider>`. Único proveedor: `IcsProvider`.
- `crates/store/src/schema.rs` y `calendar.rs`: `cal_sources(id, provider, name, config JSON, color, visible,
  interval_min, last_attempt_ms, last_ok_ms, last_error, sort)` y
  `cal_source_items(source_id, external_id, kind, first_day, last_day, editable, sync, data)`. `cal_replace_items`
  **borra y reinserta** todo el contenido de la fuente en cada sincronización (no hay sincronización incremental).
  `config` es JSON en claro dentro de la base de la libreta (cifrada si la libreta lo está).
- `SyncStatus` ya tiene `Synced / Pending / Conflict / Failed`; `ExternalItem` ya lleva `external_id`, `editable` y
  `sync`. `ItemData` no tiene asistentes, organizador, respuesta propia, enlace de videollamada, etag ni calendario de
  origen.
- HTTP: el espacio de trabajo usa **`ureq` 3.6.0** (rustls) en `app`, `meeting`, `llm-worker` y `update`. **No hay
  `reqwest`** en `Cargo.lock` (comprobado: ninguna entrada `reqwest`). También hay `ureq` 2.12.1 arrastrado por otra
  dependencia (`sherpa-onnx-sys`), `quick-xml` 0.41/0.42, `roxmltree` 0.20/0.21, `open` 5.4.5, `url` 2.5.9 y
  `zeroize`. No hay `oauth2` ni `keyring`.

---

## 1. Google Calendar API en una app de escritorio

### 1.1 Cliente OAuth y flujo

- Tipo de cliente «Desktop app». Google: las apps de escritorio abren el **navegador del sistema** y reciben la
  respuesta en una URI local; el receptor escucha en un puerto libre aleatorio de `http://127.0.0.1:puerto` o
  `http://[::1]:puerto`, y la `redirect_uri` debe coincidir con una registrada.
  https://developers.google.com/identity/protocols/oauth2/native-app
- PKCE: «Always use PKCE» (S256 recomendado). Mismo documento.
- Deprecado: el copiar/pegar manual (OOB) y los esquemas URI personalizados «ya no se admiten»; el bucle local sigue
  siendo lo recomendado para Windows, macOS y Linux. Mismo documento.
- RFC 8252 (IETF) fija lo mismo para apps nativas: navegador externo, no webviews incrustados; redirección a loopback
  con IP literal (no «localhost») y puerto cualquiera; probar IPv4 e IPv6; PKCE protege el código interceptado.
  https://www.rfc-editor.org/rfc/rfc8252.html
- **El «client secret»:** Google dice que «las apps de escritorio son clientes públicos y no pueden guardar secretos».
  En el intercambio de código y en el refresco, la documentación marca `client_secret` como **opcional**.
  https://developers.google.com/identity/protocols/oauth2/native-app
  El RFC 8252 §8.5 dice que un secreto distribuido dentro de la app no es confidencial («un usuario puede inspeccionar
  su copia»). Consecuencia: el secreto de un cliente Desktop **no es un secreto real** y puede ir en el binario, pero
  conviene no ponerlo en el repositorio de todos modos (ver §4.3). Aviso: la página dice «opcional»; no se verificó si el
  servidor lo exige en la práctica para clientes Desktop creados hoy. Hay que probarlo con un cliente real antes de
  decidir.
- Refresh tokens: «siempre se devuelven para apps instaladas»; Google limita cuántos emite por cliente/usuario y puede
  invalidar los antiguos si se supera, así que hay que guardarlos de forma persistente y reutilizarlos. Hay revocación
  programática. Mismo documento. Límite: 100 refresh tokens por cuenta de Google y por ID de cliente; caducan si no se usan
  en seis meses.
  https://developers.google.com/identity/protocols/oauth2 (sección «Refresh token expiration»).

### 1.2 Ámbitos

Lista oficial de ámbitos de Calendar (sin etiqueta de sensibilidad en la tabla):
https://developers.google.com/workspace/calendar/api/auth y
https://developers.google.com/identity/protocols/oauth2/scopes

| Necesidad | Ámbito mínimo | Descripción oficial |
|---|---|---|
| Leer eventos de todos los calendarios | `calendar.events.readonly` | «View events on all your calendars» |
| Leer también la lista y propiedades de calendarios | `calendar.calendarlist.readonly` (+ `calendar.calendars.readonly` si hace falta zona horaria/descripción) | «See the list of Google calendars you're subscribed to» |
| Leer todo en un solo ámbito | `calendar.readonly` | «See and download any calendar you can access» |
| Leer y escribir eventos | `calendar.events` | «View and edit events on all your calendars» |
| Escribir solo en calendarios propios | `calendar.events.owned` | «See, create, change, and delete events on Google calendars you own» |
| Acceso total (compartir, borrar calendarios) | `calendar` | «See, edit, share, and permanently delete all the calendars you can access» (**no pedir**) |

Recomendación de mínimos: lectura = `calendar.events.readonly` + `calendar.calendarlist.readonly`; escritura =
`calendar.events` (+ el de lista). Google pide «el ámbito más estrecho posible».
https://developers.google.com/workspace/calendar/api/auth
Google no admite autorización incremental en apps instaladas, así que si se quiere «leer ahora, escribir después» hay
que repetir el consentimiento completo. https://developers.google.com/identity/protocols/oauth2/native-app

### 1.3 ¿Sensibles o restringidos? Verificación

- **Sensibles, no restringidos (lo más probable; una parte no está en una página oficial estática).** La página de
  verificación de ámbitos sensibles dice textualmente: «Examples of sensitive scopes include reading events stored in
  Google Calendar».
  https://developers.google.com/identity/protocols/oauth2/production-readiness/sensitive-scope-verification
  Google dice que los ámbitos restringidos son «menos numerosos» que los sensibles y que su lista vigente está en el
  FAQ de verificación (https://support.google.com/cloud/answer/9110914), pero esa página se renderiza con JavaScript y
  no pude leer la lista desde aquí. Un resumen de búsqueda atribuye los restringidos a Gmail, Drive y Fit, sin que
  Calendar figure. **No verificado de primera mano**: comprobar en la consola (Google Auth Platform › Acceso a datos), que
  agrupa los ámbitos declarados en «no sensibles / sensibles / restringidos».
  https://developers.google.com/workspace/guides/configure-oauth-consent
  La tabla de ámbitos de Calendar no da etiquetas por ámbito; no asumo que `calendar` y `calendar.events` tengan la
  misma, aunque es lo esperable.
- **CASA (evaluación de seguridad):** se exige a las apps con ámbitos **restringidos** que acceden a los datos «desde o a
  través de un servidor de terceros»; reevaluación al menos cada 12 meses.
  https://developers.google.com/identity/protocols/oauth2/production-readiness/restricted-scope-verification
  Google no cobra por la evaluación; los evaluadores ponen su precio.
  https://support.google.com/cloud/answer/13463817
  Conclusión: si Calendar es sensible (no restringido), **no hay CASA**. Y Folio no tiene servidor propio que vea los datos
  (todo va del PC del usuario a Google), lo que de todos modos apunta fuera del supuesto de CASA, aunque la página no
  trata expresamente el caso «solo en el dispositivo».
- **Qué exige la verificación de ámbitos sensibles** (misma página de sensibles):
  - vídeo de demostración en inglés, subido a YouTube como «no listado», que muestre todo el flujo de consentimiento con
    el nombre de la app y el ID de cliente visibles en la barra de direcciones;
  - justificación escrita por ámbito, incluido por qué no vale uno más estrecho;
  - dominio verificado en Google Search Console (con cuenta propietaria/editora del proyecto);
  - página de inicio pública y política de privacidad en el **mismo dominio**, enlazada desde la pantalla de consentimiento,
    que explique cómo se accede, usa, almacena y comparte el dato de Google;
  - marca publicada antes de pedir verificación de datos.
- **Plazos** (estimaciones de Google, no garantizadas): verificación de marca 2–3 días hábiles; ámbitos sensibles 10 días
  hábiles; restringidos 6 semanas. https://support.google.com/cloud/answer/13463817 (La página de ámbitos sensibles dice
  «hasta 10 días».)
- **Antes de verificar:** una app sin verificar que pida ámbitos sensibles/restringidos muestra la pantalla de «app no
  verificada» y queda limitada a **100 usuarios nuevos durante toda la vida del proyecto**, sin poder reiniciarse; al
  agotarse se bloquea el inicio de sesión de nuevos usuarios.
  https://support.google.com/cloud/answer/13463817 y
  https://support.google.com/cloud/answer/7454865 (resumen de búsqueda de esa página).
  En estado «Testing» solo entran los usuarios de prueba listados (hasta 100) y el refresh token **caduca a los 7 días**
  (excepto si solo se piden nombre, correo y perfil).
  https://developers.google.com/identity/protocols/oauth2 y
  https://support.google.com/cloud/answer/7454865 (resumen de búsqueda).
- Cambios posteriores (nuevos ámbitos, cliente nuevo) pueden obligar a reverificar.
  https://support.google.com/cloud/answer/9110914 (vía resumen de búsqueda; la página en sí no se pudo leer entera).

### 1.4 Sincronización, cuotas, webhooks

- **`syncToken`:** la primera sincronización completa devuelve `nextSyncToken` solo en la última página; en las siguientes
  se envía como `syncToken` y la respuesta incluye las entradas borradas. Hay que repetir el mismo conjunto de parámetros
  de consulta (si no, 400). Si el servidor responde **410 GONE**, hay que borrar el almacén local y rehacer la
  sincronización completa. https://developers.google.com/workspace/calendar/api/guides/sync
- **Cuotas:** 10.000 peticiones/min por proyecto y 600/min por usuario; errores 403/429 con `usageLimits`; reintento con
  retroceso exponencial truncado y jitter; Google recomienda variar los intervalos ±25 %.
  https://developers.google.com/workspace/calendar/api/guides/quota
  Nota para el dueño: el límite por proyecto (10.000/min) se comparte entre **todos** los usuarios de Folio, porque todos usan
  el mismo ID de cliente. Con sondeo cada 5–15 min está lejos del límite; no se verificó si hay otras cuotas diarias.
- **Webhooks (`events.watch`):** exigen una URL HTTPS con certificado válido y los canales caducan sin renovación automática
  (hay que llamar a `watch` de nuevo).
  https://developers.google.com/workspace/calendar/api/guides/push
  Una app de escritorio no tiene URL pública, así que **sondeo con `syncToken`** (barato: devuelve solo cambios). Los
  webhooks solo valdrían con un relé propio (servidor), fuera de alcance. Mismo criterio para Microsoft (§2.5).
- Alternativa documentada: API CalDAV de Google (`https://apidata.googleusercontent.com/caldav/v2/{id}/events`), solo
  OAuth 2.0, sin Basic, sin VTODO, sin MKCALENDAR ni free-busy; 3.000 peticiones/min por usuario y proyecto.
  https://developers.google.com/workspace/calendar/caldav/v2/guide
  Pasaría igualmente por el mismo OAuth y la misma verificación, y pierde `syncToken` JSON, así que no aporta ventaja
  frente a la API REST.

---

## 2. Microsoft Graph

### 2.1 Registro y flujo

- Registro en el centro de administración de Entra: Entra ID › App registrations › New registration. «Tipos de cuenta»:
  elegir **«Any Entra ID Tenant + Personal Microsoft accounts»** (multiinquilino + personales).
  https://learn.microsoft.com/en-us/entra/identity-platform/quickstart-register-app
  Requisito: una cuenta de Azure con suscripción activa (se puede crear gratis) y al menos rol Application Developer.
  Mismo enlace.
- Plataforma «Mobile and desktop applications»; para el navegador del sistema el URI es `http://localhost`; para
  navegador incrustado, `https://login.microsoftonline.com/common/oauth2/nativeclient`. Hay que activar «Allow public
  client flows». https://learn.microsoft.com/en-us/entra/identity-platform/scenario-desktop-app-configuration
- Bucle local: `http` solo se admite para localhost; **el puerto se ignora al comparar** URIs localhost; Microsoft
  recomienda `127.0.0.1` frente a `localhost`, pero el portal no deja añadir `http://127.0.0.1` y hay que editar el
  manifiesto (`replyUrlsWithType`); **`[::1]` no está soportado**. Con audiencia que incluye cuentas personales no se admiten
  parámetros de consulta en la redirección y el máximo es 100 URIs.
  https://learn.microsoft.com/en-us/entra/identity-platform/reply-url
- Flujo de código con PKCE (`code_challenge_method=S256`), endpoint `/common` (o `/consumers`, `/organizations`). Los
  clientes públicos **no deben usar secretos ni certificados** al canjear el código. El código dura ~1 min. El refresh
  token solo se devuelve si se pidió `offline_access`; no tiene duración fija, se rota (hay que guardar el nuevo y
  descartar el viejo).
  https://learn.microsoft.com/en-us/entra/identity-platform/v2-oauth2-auth-code-flow
  Consecuencia: **Microsoft no tiene el problema del «secreto» de Google**: el cliente público se identifica solo por el
  ID de cliente, que es público.

### 2.2 Permisos y consentimiento

- Delegados `Calendars.Read` («Read user calendars») y `Calendars.ReadWrite` («Have full access to user calendars»):
  **AdminConsentRequired = No** en ambos, y ambos están disponibles para cuentas personales.
  https://learn.microsoft.com/en-us/graph/permissions-reference
  `offline_access` es obligatorio para recibir refresh token (§2.1).
  Si se quieren otros calendarios compartidos, existen `Calendars.Read.Shared` / `Calendars.ReadWrite.Shared` (mencionados
  en https://learn.microsoft.com/en-us/graph/outlook-change-notifications-overview); no verificados aquí en detalle.
- **Consentimiento de administrador:** como ningún permiso lo exige, un usuario puede consentir… **si su organización lo
  permite.** Los administradores pueden desactivar el consentimiento de usuarios, o permitirlo solo para apps de
  **editor verificado** con permisos «de bajo impacto» que ellos clasifiquen; en el segundo caso, Folio sin editor
  verificado no podrá consentir y el usuario verá «Approval required» si el flujo de petición al administrador está activo.
  https://learn.microsoft.com/en-us/entra/identity/enterprise-apps/user-admin-consent-overview
- **Verificación de editor:** insignia azul en el consentimiento. Desde noviembre de 2020, con el «consentimiento escalonado
  por riesgo» activo, los usuarios de **otros** inquilinos no pueden consentir a la mayoría de apps multiinquilino nuevas
  **sin** editor verificado; ven un aviso de editor no verificado.
  https://learn.microsoft.com/en-us/entra/identity-platform/publisher-verification-overview
  Requisitos: cuenta del Microsoft AI Cloud Partner Program verificada (la cuenta global del socio, PGA), app registrada
  con una cuenta **de trabajo o escolar de Entra** (las apps registradas con cuenta Microsoft personal **no** pueden
  verificarse), dominio de editor propio (no `*.onmicrosoft.com`) que coincida con el correo de la cuenta CPP o esté
  verificado en el inquilino, y MFA. «Microsoft no cobra por la verificación de editor.» Mismo enlace.
  Implicación: hace falta una organización (empresa o autónomo verificable por el CPP) y un dominio. No verificado:
  cuánto tarda la verificación de la cuenta CPP ni qué papeles pide a un autónomo (la página dice «minutos» solo para
  quien ya cumple los requisitos).

### 2.3 Delta de `calendarView`

- `GET /me/calendarView/delta?startDateTime=…&endDateTime=…` (más `Prefer: odata.maxpagesize=N`). Devuelve
  `@odata.nextLink` (con `$skiptoken`) hasta llegar a un `@odata.deltaLink` (con `$deltatoken`) que se guarda para la
  siguiente ronda. Los tokens son opacos y codifican el rango de fechas; `$select` no se admite; los borrados llegan con
  `"@removed": {"reason": "deleted"}`; cada calendario se sigue por separado.
  https://learn.microsoft.com/en-us/graph/delta-query-events
- El delta sin rango fijo (solo «calendario») es **solo beta**, según esa misma página. Por eso hay que fijar una ventana
  (p. ej. −1 mes a +12 meses) y **rehacer la sincronización al desplazarla**; las series aparecen expandidas en
  ocurrencias dentro de la ventana (la página dice que pueden venir instancias, ocurrencias y excepciones).
  Esto choca con la costumbre actual de guardar una sola fila con `rrule` (ver §6.3).
- Cada evento trae `@odata.etag` (visible en los ejemplos de la página anterior).
- Límites de Outlook: 10.000 peticiones por 10 minutos y 4 concurrentes **por combinación app + buzón**; ante 429 respetar
  `Retry-After`. https://learn.microsoft.com/en-us/graph/throttling-limits
- Webhooks (`/subscriptions`) necesitan `notificationUrl` pública y se renuevan; igual que Google, no encaja en escritorio
  sin servidor. https://learn.microsoft.com/en-us/graph/outlook-change-notifications-overview (el requisito exacto de
  HTTPS público y la duración máxima no están en el texto que pude leer; se remite a la tabla de duración de suscripciones
  de https://learn.microsoft.com/en-us/graph/change-notifications-overview, no consultada).

### 2.4 Exchange local y EWS

- Microsoft anunció que **desde el 1 de octubre de 2026 empieza a bloquear EWS en Exchange Online**; EWS «seguirá
  totalmente soportado» para buzones de Exchange local (on‑premises); recomienda Graph para Exchange Online.
  https://techcommunity.microsoft.com/blog/exchange/retirement-of-exchange-web-services-in-exchange-online/3924440
  (hoy es 2026-12-11: la retirada ya ha empezado; no verifiqué el calendario real de bloqueo por inquilino).
- Qué queda para los servidores locales: Graph **no** accede a un Exchange puramente local (no figura en ninguna de las
  páginas leídas; deducción). Las opciones serían EWS (solo existe para local), o ICS publicado, o CalDAV si el servidor lo
  ofrece (no verificado: Exchange no habla CalDAV de forma nativa, según mi conocimiento previo, que aquí no se
  confirmó). **Recomendación: no soportar Exchange local en la primera entrega**; decir «sin hacer» y ofrecer la
  suscripción ICS que ya existe.

### 2.5 Sondeo en lugar de notificaciones

Igual que Google: sondeo con `deltaLink` cada N minutos (intervalo por cuenta, el campo `interval_min` ya existe).

---

## 3. iCloud y CalDAV genérico

### 3.1 Autenticación

- iCloud: Apple **no ofrece OAuth ni API REST** de Calendar para terceros (las fuentes oficiales leídas solo hablan de
  contraseñas de app). Para apps de otros desarrolladores se usa una **contraseña específica de app**: exige verificación en
  dos pasos, se genera en account.apple.com, hay un máximo de **25 activas**, y **cambiar o restablecer la contraseña de la
  cuenta las revoca todas**. https://support.apple.com/en-us/102654
- Servidor de iCloud: `https://caldav.icloud.com`, usuario = correo de la cuenta Apple, y puede redirigir a un host de
  partición (`pNN-caldav.icloud.com`). **Fuente no oficial** (Apple no lo documenta en las páginas que pude leer; vienen de
  documentación de terceros como Home Assistant y Nylas): https://www.home-assistant.io/components/caldav y
  https://developer.nylas.com/docs/cookbook/calendar/apple-calendar-api/ . Hay que probarlo con una cuenta real.
- Fastmail: `https://caldav.fastmail.com/`; **no vale la contraseña normal**, hay que usar una contraseña de app.
  https://www.fastmail.help/hc/en-us/articles/1500000278342-Server-names-and-ports
- Nextcloud: ruta `remote.php/dav/principals/users/<usuario>/`, contraseña de app desde Ajustes › Seguridad.
  https://docs.nextcloud.com/server/latest/user_manual/en/groupware/sync_ios.html
  Un servidor CalDAV genérico es, por tanto, «URL + usuario + contraseña (de app)» con autenticación Basic sobre TLS
  (Digest/Bearer posibles; no investigado más).

### 3.2 Descubrimiento (RFC 6764)

- Con una dirección de correo o un dominio: búsqueda SRV `_caldavs._tcp` (TLS) y, si no hay, `_caldav._tcp`; un registro
  TXT puede dar la ruta (`path`); si no hay TXT, se usa `/.well-known/caldav`, que es un simple desvío («los servidores NO
  DEBEN ubicar el servicio real en esa URI») y el cliente debe seguir la redirección. Sin DNSSEC, los SRV pueden
  falsificarse: preferir TLS, comprobar que el destino SRV coincide con el dominio y, si no, **preguntar al usuario**;
  verificar el certificado según el RFC 6125. https://www.rfc-editor.org/rfc/rfc6764.html
- Después, el descubrimiento CalDAV: `current-user-principal` → `calendar-home-set` → listar colecciones. El RFC 4791 define
  `calendar-home-set` («para que el usuario encuentre fácilmente los calendarios del principal»).
  https://www.rfc-editor.org/rfc/rfc4791.html (el resto de la cadena `current-user-principal` está en RFC 5397, no consultado).

### 3.3 Sincronización

- **Preferente: `sync-collection` (RFC 6578):** REPORT con el último `sync-token` (vacío = completa); el servidor devuelve
  los cambios y un token nuevo, opaco. Los borrados vienen como respuesta 404 sin propstat. Un token caducado provoca un
  error con la precondición `valid-sync-token` y el cliente rehace la sincronización completa. Un 507 dentro de un 207 solo
  indica **truncado**: se sigue paginando con el token nuevo. https://www.rfc-editor.org/rfc/rfc6578.html
- **Alternativa heredada: ctag + etag.** `getctag` (extensión de Apple/CalendarServer) cambia cuando cualquier recurso de la
  colección cambia, pero está **obsoleto en favor de sync-collection**; los clientes «no deben depender de él».
  https://github.com/apple/ccs-calendarserver/blob/master/doc/Extensions/caldav-ctag.txt
  Plan: comprobar si la colección ofrece `sync-token`; si no, caer a ctag + comparar etags (`calendar-query` o
  `PROPFIND` con `getetag`) y pedir solo los recursos cuyo etag cambió (`calendar-multiget`, RFC 4791).
- Lectura de un rango: `calendar-query` REPORT con filtro `time-range`; las series se expanden para decidir si una
  ocurrencia cae en el rango. https://www.rfc-editor.org/rfc/rfc4791.html (Para la primera versión, bajar todo y filtrar
  en local, como ya hace ICS.)

### 3.4 Escritura

- Crear: `PUT` a una URI nueva con **`If-None-Match: *`**; actualizar: `PUT` con **`If-Match: <ETag>`**; el recurso no puede
  mezclar tipos de componente (salvo `VTIMEZONE`); el `UID` debe ser único en la colección; la colección anuncia lo que
  admite en `supported-calendar-component-set`. https://www.rfc-editor.org/rfc/rfc4791.html
  Si falla `If-Match` (412) hay conflicto: volver a leer, y marcar `SyncStatus::Conflict` en lugar de pisar.
- Folio guarda `ItemData` en JSON, no el iCalendar original. Para escribir sin perder propiedades desconocidas (alarmas
  complejas, asistentes, `X-`…), hay que **guardar el `.ics` original** de cada recurso y modificarlo, no regenerarlo
  entero. (Recomendación de diseño, no de una fuente.)

---

## 4. Seguridad en el escritorio

### 4.1 Dónde guardar los tokens

- Crate `keyring` 4.2.0 (MIT OR Apache-2.0, MSRV 1.88; actualizado 2026-08-29). Cambio importante: desde la 4.x es sobre todo
  una **envoltura** de `keyring-core` + «almacenes» en crates aparte. Con la característica `v1` (por defecto) conserva la
  API clásica de guardar/leer/borrar secretos de texto o binarios en los almacenes nativos de Mac, Windows y \*nix; para
  controlar qué almacén usar, el README manda depender de `keyring-core` y de los crates de almacén concretos.
  https://github.com/open-source-cooperative/keyring-rs y https://docs.rs/keyring/latest/keyring/
  https://crates.io/crates/keyring
- Almacenes (todos MIT OR Apache-2.0): `windows-native-keyring-store` 1.1.0 (Credential Manager), `apple-native-keyring-store`
  1.0.3 (Keychain), `zbus-secret-service-keyring-store` 1.0.1 (Secret Service con zbus, sin libdbus; Folio ya compila
  `zbus` 5/6 por otras dependencias) y `dbus-secret-service-keyring-store` 1.1.0; además `linux-keyutils-keyring-store`.
  https://crates.io/crates/windows-native-keyring-store , https://crates.io/crates/apple-native-keyring-store ,
  https://crates.io/crates/zbus-secret-service-keyring-store , https://crates.io/crates/linux-keyutils-keyring-store
- **Límite en Windows:** el blob de una credencial no puede pasar de `CRED_MAX_CREDENTIAL_BLOB_SIZE` = 5\*512 = **2560
  bytes**. https://learn.microsoft.com/en-us/windows/win32/api/wincred/ns-wincred-credentiala
  Un refresh token de Microsoft puede ser largo; guardar **solo el refresh token** (no el JSON con tokens de acceso e ID) y
  medirlo con tokens reales. Si no cabe, guardar una clave aleatoria en el llavero y el token cifrado fuera.
- Windows: el almacén usa un mutex por SID porque el Credential Manager pierde actualizaciones concurrentes.
  https://github.com/open-source-cooperative/windows-native-keyring-store
- Linux: Secret Service necesita un servicio en marcha (GNOME Keyring, KWallet…); en sesiones sin él (servidores, algunos
  gestores de ventanas) **no hay llavero**. No lo verifiqué en una fuente oficial de keyring; hay que probarlo y tener
  alternativa.

**Comparación**

| | Llavero del sistema | Cifrado dentro de la libreta |
|---|---|---|
| Protege contra copiar la carpeta de datos | Sí (el token no viaja con la libreta ni con las copias `.foliobackup`) | Solo si la libreta está cifrada |
| Sincronización en segundo plano con libreta cerrada | **Sí** | No: hace falta la clave de la libreta |
| Funciona en los 3 sistemas | Windows/macOS sí; Linux depende de Secret Service | Sí, igual en todos |
| Copias de seguridad | No incluye el token: al restaurar hay que volver a iniciar sesión (bien: no se filtra) | Se llevaría el token dentro del `.foliobackup` |
| Una libreta, varias máquinas | Cada máquina inicia sesión | Mismo token en todas (riesgo y revocaciones cruzadas) |

**Recomendación:** llavero para los tokens (refresh y, si se persiste, de acceso), una entrada por cuenta
(`servicio = "folio.cuenta"`, usuario = id de la fuente). En `cal_sources.config` solo van datos **no secretos**: proveedor,
correo, URL del servidor, ids de calendario remoto y tokens de sincronización (`syncToken`, `deltaLink`).
Contraseñas de app de iCloud/CalDAV: igual, al llavero (son credenciales completas de la cuenta de calendario).

**Si el llavero no existe (Linux sin Secret Service):** decir con claridad «no hay almacén seguro», y ofrecer guardar el
secreto cifrado en la libreta **solo si** está cifrada; si la libreta no está cifrada, **no guardar** tokens y pedir
iniciar sesión en cada arranque. No guardar nunca en claro en un fichero.

### 4.2 Libreta cifrada

- Con el llavero, la sincronización del calendario puede hacer la petición de red aunque la libreta esté bloqueada, pero
  **no puede escribir** el resultado (la base está cifrada). Dos caminos: (a) sincronizar solo con la libreta abierta
  (lo simple; el calendario de una libreta bloqueada ya muestra «Ocupado»), o (b) guardar en memoria y volcar al
  desbloquear. Recomiendo (a) y que `last_error` diga «libreta bloqueada».
- Los títulos de eventos externos son datos del usuario; viven en `cal_source_items.data`, dentro de la base cifrada. No
  registrar títulos ni tokens en el registro de la app (CI público).
- Cada libreta tiene sus propias fuentes y su propia entrada de llavero: no cruzar cuentas entre libretas (coherente con
  la regla de Quill de no cruzar datos).

### 4.3 Distribuir el client ID en un repositorio público

- Un **ID de cliente no es secreto** (se ve en la URL del navegador; Google exige incluso que aparezca en el vídeo de
  verificación). Microsoft usa solo el ID para clientes públicos (§2.1). El **secreto de Google para Desktop** no es
  confidencial (§1.1).
- Aun así, siguiendo la regla del proyecto («ningún secreto en el repositorio»), y de forma análoga a la clave pública del
  actualizador (`RELEASE_PUBLIC_KEY`, que sí es pública):
  - IDs de cliente de Microsoft y Google en el repositorio como **constantes públicas** (o en un fichero de
    configuración versionado) → decisión del dueño; no es un secreto.
  - **Secreto de cliente de Google**: inyectarlo en la compilación desde un secreto de Actions
    (`env!`/`option_env!` en `build.rs`), no en el código. Las compilaciones locales de desarrollo lo toman de una variable
    de entorno (`FOLIO_GOOGLE_CLIENT_SECRET`), igual que ya se hace con `FOLIO_CHANNEL`. Aviso honesto: seguirá estando en
    el binario público; el valor de ocultarlo es solo no dejarlo en el historial de git ni en el código fuente.
  - Si faltan en tiempo de compilación (forks, compilaciones de desarrollo), el proveedor aparece como «no disponible en esta
    compilación» en el diálogo, no oculto (regla del dueño de no ocultar opciones sin decirlo).
  - Permitir que el usuario avanzado ponga **su propio** ID de cliente (útil mientras Folio no esté verificado: con tu propio
    proyecto de Google en modo Testing tienes hasta 100 usuarios de prueba, pero tokens de 7 días; mejor con tu propio
    cliente publicado «para uso personal» — ver exenciones en
    https://developers.google.com/identity/protocols/oauth2/production-readiness/restricted-scope-verification).
- Distintas identidades de compilación (estable/beta/nightly): dar a Nightly un registro y un ID distintos evita que sus
  redirecciones o consentimientos se mezclen con los de la Beta; para Microsoft vale uno solo con `http://localhost`
  (el puerto se ignora), para Google basta el bucle local con puerto libre. Decisión abierta.

---

## 5. Crates de Rust candidatos

Datos de crates.io (consultados el 2026-12-11 por su API pública). Licencia / última versión / actualización / descargas
recientes.

| Crate | Licencia | Versión (actualización) | Notas |
|---|---|---|---|
| `oauth2` | MIT OR Apache-2.0 | 5.0.0 (2025-01-21) | Tipado, PKCE, cliente HTTP intercambiable (`SyncHttpClient`/`AsyncHttpClient`); adaptadores `reqwest` (por defecto), `curl`, `ureq`. https://docs.rs/oauth2/5.0.0/oauth2/ |
| `reqwest` | (no consultada) | 0.13.5 | **No está en `Cargo.lock`**; añadirlo duplicaría la pila HTTP. |
| `ureq` | MIT OR Apache-2.0 | 3.6.0 (2026-12-05) | Ya en uso (rustls). |
| `libdav` | **ISC** | 0.12.0 (2026-12-07) | Cliente CalDAV/CardDAV; activo; depende de `hyper` 1, `http`, `tokio`, `roxmltree`, `domain` (DNS para RFC 6764). Basado en tokio/async. https://crates.io/crates/libdav |
| `minicaldav` | **GPL-3.0-or-later** | 0.8.0 (2023-07-02) | **Descartado**: licencia incompatible con un repositorio propietario; sin mantenimiento. |
| `fast-dav-rs` | **LGPL-3.0** | 0.19.0 (2026-10-04) | Descartado por licencia; casi sin uso (≈5 mil descargas). |
| `caldav-utils`, `caldav` | — | 0.7.1 (2023), 0.1.0 (2018) | Abandonados. |
| `google-calendar3` | MIT | 7.0.0+20251214 (2026-01-01) | Generado automáticamente (google-apis-rs); cliente completo de Calendar v3; asíncrono con `hyper`/`tokio` y su propio autenticador (`yup-oauth2`). https://crates.io/crates/google-calendar3 |
| `yup-oauth2` | MIT OR Apache-2.0 | 12.1.2 (2026-01-07) | Flujo «installed» (loopback), usado por `google-calendar3`. |
| `icalendar` | MIT/Apache-2.0 | 0.17.17 (2026-10-26) | Constructor/analizador iCalendar; Folio ya tiene su propio `ics.rs`. |
| `keyring` / `keyring-core` | MIT OR Apache-2.0 | 4.2.0 / 1.1.0 | §4.1. |
| `webbrowser` / `open` | MIT OR Apache-2.0 / MIT | 1.2.8 / 5.4.5 | `open` ya está en el árbol; sirve para abrir el navegador. |
| `tiny_http` | MIT OR Apache-2.0 | 0.12.0 (2022-10-06) | Servidor para el receptor de bucle local; sin actualizar desde 2022. |

Hallazgos:

1. **`oauth2` 5.0.0 y `ureq`:** su característica `ureq` depende de **`ureq` ^2**, y Folio usa `ureq` 3. Usarla supondría
   un segundo `ureq` 2 (ya existe en el árbol por otra dependencia) o escribir el adaptador `SyncHttpClient` sobre `ureq`
   3. Además la última versión es de enero de 2025 y arrastra `sha2` 0.10 y `rand` 0.8 (Folio tiene `sha2` 0.11, `rand`
   0.9). Conclusión: el flujo de código + PKCE + refresco son ~200 líneas (generar verificador, S256, URL, receptor de
   bucle, canje, refresco) y es más sencillo **implementarlo a mano sobre `ureq` 3** con los mismos RFC (6749, 7636,
   8252) que arrastrar la crate. Es decisión de diseño; `oauth2` es válida si se prefiere un componente probado. Las
   dependencias de `oauth2` salen de https://crates.io/crates/oauth2 (API de dependencias).
2. **`google-calendar3`** está bien mantenida (versión de diciembre de 2025), pero trae su propio cliente `hyper`/`tokio`
   y su propio OAuth: choca con el `ureq` bloqueante del proyecto y duplica dependencias. Para el puñado de llamadas
   necesarias (calendarList, events.list con `syncToken`, insert/patch/delete) **recomiendo JSON a mano con `serde_json`**
   sobre el mismo cliente HTTP que Microsoft.
3. **`libdav`** es el único candidato CalDAV razonable (ISC, permisiva, mantenido) pero es **async con `hyper`/`tokio`**.
   Folio ya tiene `tokio` en el árbol (1.54.1) pero la regla es proveedores bloqueantes fuera del hilo de interfaz. Dos
   opciones: (a) `libdav` dentro de un `tokio` de un solo hilo creado por proveedor; (b) un cliente mínimo propio de
   PROPFIND/REPORT/PUT sobre `ureq` 3 + `roxmltree` (ya en el árbol; unos 400–600 líneas con pruebas). Con (b) se evita
   `hyper`, `hyper-rustls` y `domain` (el DNS SRV exigiría igualmente una dependencia, quizá `hickory-resolver`, no
   evaluada). Recomiendo evaluar (a) con una prueba de concepto antes de decidir; no la hice.
4. Hay que usar **la misma** pila TLS (rustls) en todo; `libdav` pide a quien la use elegir conector TLS (sus
   dependencias de desarrollo incluyen `hyper-rustls`).

---

## 6. Encaje con `CalendarProvider`

### 6.1 Qué falta (contrastado con `provider.rs` y el almacén)

1. **Autenticación.** Hoy `Source.config` es todo lo que sabe un proveedor y `HttpGet` no lleva cabeceras. Falta: un
   «gestor de credenciales» (llavero), el flujo interactivo de alta (navegador + receptor de bucle) y renovación de tokens;
   los proveedores no deben abrir navegadores (son bloqueantes y sin interfaz).
2. **Varios calendarios por cuenta.** Una cuenta de Google/Microsoft/CalDAV tiene N calendarios (el modelo actual es
   1 `Source` = 1 calendario: ICS). Hace falta decidir si una cuenta es una `Source` con subcalendarios o N `Source`
   enlazadas a una cuenta.
3. **Sincronización incremental.** `fetch` devuelve siempre todo y `cal_replace_items` borra y reinserta. Faltan: un estado
   de sincronización persistente (`syncToken`/`deltaLink`/`sync-token`/ctag), la devolución de **cambios y borrados**, y
   la invalidación (410 en Google, `valid-sync-token` en CalDAV).
4. **Escritura.** `push(&Source, &ExternalItem)` existe pero: no distingue crear/editar/borrar, no recibe etag, no
   devuelve el nuevo id/etag, y no hay cola de pendientes ni reintentos (`SyncStatus::Pending/Failed/Conflict` existen,
   pero nada los alimenta). Tampoco hay «mover a otro calendario».
5. **Asistentes y respuestas.** `ItemData` no tiene organizador, asistentes, estado de respuesta propia, enlace de
   reunión, «ocupado/libre», visibilidad ni adjuntos. Las respuestas (aceptar/rechazar) son una operación distinta de
   editar. Graph y Google las tienen como llamadas propias; en CalDAV se hace con `PARTSTAT` en el `.ics` (scheduling,
   RFC 6638; no consultado aquí).
6. **Series.** `ItemData` guarda `rrule` + `exdates` en una fila. Graph (delta de `calendarView`) entrega **ocurrencias
   expandidas** y excepciones; Google (`singleEvents=false`) entrega la serie y sus excepciones como eventos aparte con
   `recurringEventId`. Hace falta un campo `series_id`/`original_start` o un tipo «excepción de serie». El dueño ya
   dejó anotado que «arrastrar un evento recurrente mueve la serie».
7. **Zona horaria y todo-el-día** hay que revisarlas por proveedor (Graph devuelve `dateTime` + `timeZone` con nombres de
   Windows en algunos casos; no verificado aquí).
8. **Estado de la cuenta:** «hay que volver a iniciar sesión» no es un `FetchErrorKind::Auth` cualquiera: debe verse en la
   interfaz con una acción (reautenticar) y no reintentar sin parar.

### 6.2 Cambios concretos propuestos (solo en el documento)

```rust
// --- identidad y credenciales -------------------------------------------------
pub struct Account { pub id: String, pub provider: String, pub display: String /* correo */, pub config: Json }

/// Quien guarda secretos (llavero). Implementaciones: keyring, memoria (pruebas).
pub trait SecretStore: Send + Sync {
    fn get(&self, account_id: &str) -> Result<Option<Secret>, FetchError>;
    fn put(&self, account_id: &str, s: &Secret) -> Result<(), FetchError>;
    fn delete(&self, account_id: &str) -> Result<(), FetchError>;
}

/// Alta interactiva: la lleva la app (abre navegador, escucha en bucle local), no el proveedor.
pub enum SignIn {
    OAuth { auth_url: String, redirect_loopback: bool },      // Google, Microsoft
    Password { server_hint: Option<String>, help: &'static str }, // iCloud, CalDAV: contraseña de app
    None,                                                        // ICS
}

// --- sincronización ----------------------------------------------------------
pub struct RemoteCalendar { pub id: String, pub name: String, pub color: Option<String>,
                            pub writable: bool, pub is_primary: bool }

/// Estado opaco guardado por (cuenta, calendario): syncToken, deltaLink, sync-token, ctag.
pub struct SyncState(pub Option<String>);

pub enum Change { Upsert(ExternalItem), Remove { external_id: String } }

pub struct Delta {
    pub changes: Vec<Change>,
    pub next: SyncState,
    pub full: bool,            // true = sustituye todo (primera vez o 410 / token caducado)
    pub warnings: Vec<String>,
}

pub trait CalendarProvider: Send + Sync {
    // ... id, label, validate (existentes) ...
    fn sign_in(&self) -> SignIn { SignIn::None }
    fn list_calendars(&self, acc: &Account, s: &dyn SecretStore) -> Result<Vec<RemoteCalendar>, FetchError>;
    /// Sustituye a `fetch`: con `SyncState(None)` hace la completa; si el proveedor no sabe de incrementos
    /// (ICS), devuelve siempre `full: true`.
    fn sync(&self, acc: &Account, cal: &RemoteCalendar, st: &SyncState, s: &dyn SecretStore) -> Result<Delta, FetchError>;
    fn capabilities(&self) -> Caps; // reemplaza a `writable()`
    fn write(&self, acc: &Account, cal: &RemoteCalendar, op: WriteOp, s: &dyn SecretStore) -> Result<Written, FetchError>;
    fn respond(&self, ..., item: &ExternalItem, answer: Rsvp) -> Result<Written, FetchError> { unsupported }
}

pub struct Caps { pub write: bool, pub attendees: bool, pub respond: bool, pub incremental: bool, pub tasks: bool }
pub enum WriteOp { Create(ItemData), Update { id: String, etag: Option<String>, data: ItemData, scope: SeriesScope }, Delete { id: String, etag: Option<String>, scope: SeriesScope } }
pub enum SeriesScope { ThisOnly, ThisAndFollowing, All }   // coincide con el mockup de series (fase 0)
pub struct Written { pub external_id: String, pub etag: Option<String>, pub sync: SyncStatus }
pub enum Rsvp { Accept, Tentative, Decline }
```

- `FetchErrorKind` gana `AuthExpired` (hay que reautenticar; no reintentar), `Conflict` (412/etag), `Throttled(retry_after)`
  y `SyncTokenInvalid` (el motor hace sincronización completa), además de los actuales.
- `ItemData` (o un `ExternalExtras` junto a él para no tocar lo propio) gana, opcionales y con `serde(default)`:
  `etag`, `organizer`, `attendees: Vec<{email, name, status, optional}>`, `my_response`, `meeting_url`, `busy`,
  `series_id`, `original_start`, y `raw_ics: Option<String>` para CalDAV (§3.4).
- Compatibilidad: `IcsProvider` implementa `sync` devolviendo todo con `full: true` y `Caps::default()`; el trait actual
  puede mantenerse con una implementación por defecto de `sync` que llame a `fetch`, de forma que ICS no cambia.

### 6.3 Almacén

- `cal_sources`: un campo `account_id TEXT NULL` y `remote_id TEXT NULL` (id del calendario en el proveedor), y
  `sync_state TEXT NULL`. Mejor tabla nueva **`cal_accounts`** (`id`, `provider`, `display`, `config`, `status`,
  `created_at`) para que N fuentes cuelguen de una cuenta y «cerrar sesión» borre cuenta, secreto y fuentes juntas.
  Es migración de esquema: la regla del dueño exige copia de seguridad automática antes de cambiar el formato.
- `cal_replace_items` se complementa con `cal_apply_delta(source_id, delta)`: transacción única que aplica `Upsert`/`Remove`
  (o sustituye todo si `full`) y guarda `sync_state` en el mismo commit (si se guarda aparte puede perderse un cambio).
- Cola de salida: `cal_outbox(source_id, external_id, op, payload, attempts, last_error)` para trabajar sin conexión
  y reintentar; `SyncStatus::Pending/Failed` se derivan de ella.
- Series: ver 6.1.6; el índice `first_day/last_day` actual funciona con una fila por ocurrencia (Graph) o por serie con
  `last_day` nulo (Google/CalDAV).
- Seguridad: el almacén no recibe tokens, solo ids.

---

## 7. Decisiones para el dueño

### 7.1 Quién registra qué, con qué cuenta y a qué coste

| Plataforma | Qué se registra | Cuenta necesaria | Coste (según la fuente) |
|---|---|---|---|
| Google | Proyecto en Google Cloud + pantalla de consentimiento + cliente OAuth «Desktop app» | Una cuenta de Google propietaria del proyecto (conviene una cuenta de la marca, no personal; Search Console exige que sea propietaria o editora) | La verificación en sí: **la fuente leída no dice que se cobre**; «Google no cobra por la evaluación de seguridad» https://support.google.com/cloud/answer/13463817 . Ámbitos sensibles: **sin CASA** (§1.3). |
| Microsoft | Registro de app en Entra (multiinquilino + personales, cliente público, `http://localhost`) | Cuenta de Azure/Entra con rol Application Developer; **si se quiere editor verificado, debe ser una cuenta de trabajo/escolar de Entra, no una cuenta Microsoft personal** | Registro: gratis (cuenta de Azure gratuita, https://learn.microsoft.com/en-us/entra/identity-platform/quickstart-register-app). Verificación de editor: «sin cargo», pero exige cuenta CPP verificada y dominio. https://learn.microsoft.com/en-us/entra/identity-platform/publisher-verification-overview |
| Apple/iCloud, CalDAV | Nada | — | 0 |

Sobre CASA, explícito, como pidió el dueño: **para un ámbito sensible como la lectura de Calendar no hace falta CASA**; CASA
es para restringidos que pasan por un servidor. Que `calendar`/`calendar.events` sean sensibles (y no restringidos) se apoya
en el ejemplo oficial «reading events stored in Google Calendar» como ámbito sensible y en que Google dice que los
restringidos son pocos, pero **la clasificación exacta por ámbito la muestra la consola del proyecto y no pude leerla**:
confirmarlo allí antes de comprometer plazos. Si algún ámbito resultara restringido, habría que asumir CASA con un evaluador
(precio libre, no publicado por Google) y reevaluación anual.

### 7.2 Dominio y política de privacidad

- Google: dominio propio verificado en Search Console, página de inicio pública y política de privacidad **en el mismo
  dominio** (si no, no hay verificación). Debe explicar cómo se accede, usa, almacena y comparte el dato de Google (aquí:
  «nada sale del equipo del usuario salvo hacia Google/Microsoft; sin servidores de Folio»; confirmar que es cierto con
  actualizador y errores). https://developers.google.com/identity/protocols/oauth2/production-readiness/sensitive-scope-verification
- Microsoft: dominio de editor propio y que coincida con el correo de la cuenta CPP (para editor verificado).
  https://learn.microsoft.com/en-us/entra/identity-platform/publisher-verification-overview
- El dueño ya dijo que los textos legales (privacidad, marca) los pone él (CLAUDE.md). Esto los convierte en **requisito
  previo** de Google y de Microsoft verificado. Un repositorio de GitHub no vale como dominio de Google (no hay evidencia
  oficial de que sirva y la verificación pide control de DNS/Search Console; no verificado).

### 7.3 Qué funciona antes de verificar

- **Google sin verificar:** modo Testing: hasta 100 usuarios de prueba **añadidos a mano**, tokens de refresco de **7 días**
  (reiniciar sesión cada semana); publicado sin verificar: pantalla de «app no verificada» y tope de **100 usuarios nuevos de
  por vida**, no recuperable. Sirve para el dueño y un grupo pequeño de pruebas, no para el acceso anticipado abierto.
  https://developers.google.com/identity/protocols/oauth2 , https://support.google.com/cloud/answer/13463817
- **Microsoft sin editor verificado:** cuentas personales y la organización del propio registro funcionan; en otras
  organizaciones, según su política, el usuario no podrá consentir (§2.2) y habrá que pedir al administrador. No hay tope de
  usuarios que se haya leído.
- **iCloud/CalDAV:** funciona hoy, sin registro, con contraseña de app.

### 7.4 Orden recomendado

1. **CalDAV genérico + iCloud (y Fastmail/Nextcloud).** No necesita registro, dominio ni verificación; cubre a iCloud, que
   no tiene otra vía oficial; obliga a construir lo común (cuentas, llavero, sincronización incremental, escritura con
   etag, cola de salida), que reutilizarán los demás; y se puede probar de verdad (servidor Radicale/Nextcloud local en
   CI). Riesgos: descubrimiento y particiones de iCloud solo comprobables con una cuenta real.
2. **Microsoft Graph.** Registro gratis, **sin secreto de cliente**, sin consentimiento de administrador y sin tope de
   usuarios; delta de `calendarView` sólido y documentado. Lo único exigente es el editor verificado para organizaciones
   estrictas, que puede esperar (con aviso). Cuentas de trabajo y Outlook.com cubren mucha gente.
3. **Google.** Es el que más trabajo no técnico exige (dominio, política, vídeo, justificación, 10+ días, reverificación
   si cambian los ámbitos) y el único con tope de 100 usuarios sin verificar y secreto «no secreto» que gestionar. Mejor
   empezar la gestión del dominio y la política **en paralelo desde ya** (plazo largo, no técnico) e implementar el
   código cuando la verificación esté en marcha, o ya en modo Testing para el dueño. Como paso previo barato se puede
   ofrecer **ICS secreto de Google** (el que ya funciona hoy) para quien no quiera esperar.
4. Exchange local: «sin hacer» (§2.4). Mientras tanto, ICS.

Cada paso, para cada sistema operativo, se informaría con las etiquetas de CLAUDE.md («solo compila», «probado en CI»,
«sin hacer»); el flujo de navegador + bucle local, el llavero (Credential Manager / Keychain / Secret Service) y la
apertura del navegador son piezas **de sistema** y deben ir detrás de una interfaz propia (como `tray.rs`), con
implementación en los tres sistemas. El llavero en Linux sin Secret Service es el caso a probar en CI.

### 7.5 Preguntas abiertas para el dueño

1. ¿Qué cuenta y qué organización/dominio se usan para Google Cloud y Entra (y para el CPP si se quiere editor
   verificado)? ¿Hay dominio propio y quién redacta la política de privacidad?
2. ¿Se acepta empezar por CalDAV/iCloud y retrasar Google hasta tener dominio y política?
3. ¿Solo lectura primero (ámbito mínimo `calendar.events.readonly`/`Calendars.Read`) o ya lectura y escritura? Pedir
   escritura exige reautorizar después en Google (sin autorización incremental), así que conviene decidirlo antes del
   primer despliegue.
4. ¿Tokens solo en llavero y, si no existe (Linux), pedir iniciar sesión cada vez, o permitir guardar cifrado en la libreta
   cifrada?
5. ¿Los IDs de cliente van en el repositorio como constantes públicas? ¿Un registro distinto para Nightly?
6. ¿Exchange local fuera de la primera entrega?

---

## 8. Resumen de lo no verificado

- Etiqueta exacta (sensible/restringido) de cada ámbito de Calendar en la consola de Google (página de FAQ renderizada con
  JavaScript, no legible aquí).
- Si Google exige `client_secret` en el canje para clientes Desktop actuales (la documentación dice «opcional»).
- Servidores de iCloud: la ruta y el redireccionamiento por partición vienen de documentación de terceros.
- Duración máxima de suscripciones de Graph y requisitos de las notificaciones (no se usan en escritorio).
- Tiempo y papeles de la verificación de la cuenta CPP de Microsoft para un autónomo.
- Compatibilidad de Exchange local con CalDAV/Graph; calendario real de bloqueo de EWS en cada inquilino.
- Tamaño real de los refresh tokens de Microsoft frente a los 2560 bytes de Windows.
- Comportamiento de `libdav` con iCloud y Fastmail (no se probó).
- Nada de esto se ha probado en Windows, macOS o Linux: es solo lectura de documentación.
