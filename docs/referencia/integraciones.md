# Integraciones y puente local

Fuente: FEATURES.md §29 (l. 1539-1585), `FolioApp\docs\integrations\LOCAL_HTTP_API.md`, `docs\spikes\SLACK_TEAMS.md`. Código: `lib\services\{jira,github,gitlab,trello,youtrack,slack,teams,discord,spotify,ytmusic,media,integrations,mcp,weather,calendar}\`, `lib\features\settings\*_integration_settings.dart`.

Todas viven en Ajustes > Integraciones (subsecciones «Gestión de proyectos», «Desarrollo», «Comunicación», «Música»), más «Conexiones activas» («Apps que ya pueden interactuar con Folio»). Las tareas externas se vinculan al bloque `kanban` (ver `editor-y-bloques.md`).

## I1. Integraciones de gestión de proyectos y desarrollo

| Integración | Qué hace el usuario | Autenticación | Dónde más aparece | Estado |
|---|---|---|---|---|
| Jira (Cloud y Server/DC) | varias conexiones; fuentes por tablero; importar y empujar incidencias como tarjetas; mapeo de columnas/prioridad; comentarios, adjuntos | OAuth 2.0 (3LO) con PKCE (intercambio vía backend; redirección en puerto de bucle local fijo) / manual en Server | Kanban | real, la mayor |
| GitHub | repos, issues y opcionalmente PR; mapeo; comentarios; asignados | token personal pegado | Kanban, widget de Inicio | real |
| GitLab | proyectos, issues, MR; URL propia | token personal | Kanban | real |
| Trello | tableros, tarjetas, checklists, adjuntos, comentarios | token (Power-Up) pegado | Kanban | real |
| YouTrack | proyectos, consultas, crear/actualizar/borrar | token permanente + URL base | Kanban; también recibe los reportes de diagnóstico del backend | real |

- **Opciones y valores por defecto**: sin conexiones por defecto; `jiraOAuthClientId` (anulable para pruebas). Cada una con su ajuste de «autoImport» y «createOnQuickAdd» por tablero.
- **Reglas y casos límite**: FEATURES.md §29 dice 11 plataformas con OAuth o tokens (para GitHub/GitLab/Trello «OAuth / PAT»): el código usa solo token pegado. Tokens en el almacén seguro del SO.
- **Dependencias**: servicio externo; Jira OAuth pasa por el backend.
- **Fuente**: §29 l. 1559-1574; código.
- **En la reescritura**: F7 («Jira, YouTrack, Trello», «GitHub, GitLab»).

## I2. Mensajería

| Integración | Qué hace | Auth | Estado |
|---|---|---|---|
| Slack | notificaciones (comentario, nueva tarea, cambio de estado); comandos entrantes `/folio create task "T"`, `list tasks`, `complete task "T"` | URL de webhook pegada o OAuth | real, pequeña |
| Microsoft Teams | igual con Outgoing Webhook + token | URL de webhook | real, pequeña |
| Discord | solo notificaciones salientes por webhook + mensaje de prueba | URL de webhook | mínima |

- **Opciones y valores por defecto**: pestañas «Conexiones» / «Notificaciones» / «Comandos»; «Generar código de enlace» (15 min; `/folio link {code}`); requiere sesión Folio Cloud y libreta desbloqueada para comandos.
- **Reglas y casos límite**: los comandos entrantes llegan por un buzón de comandos pendientes del backend, procesado con la libreta desbloqueada (`IntegrationCommandProcessor`). `IntegrationsMarkdownCodec` traduce a Markdown de Slack/Discord/Teams/Telegram (Telegram: sin ajustes visibles).
- **Dependencias**: backend para el proxy de webhooks.
- **Fuente**: §29; código.
- **En la reescritura**: «Slack, Teams, Discord» F7.

## I3. Música y medios del sistema

- **Qué hace**: reproductor «Now Playing» con Spotify, YouTube Music (experimental, exclusivo con Spotify: `activeMusicProvider`) o los controles multimedia del SO.
- **Opciones y valores por defecto**: Spotify: cuenta (OAuth PKCE), dispositivos, reproducir/pausar, letra, lista de foco, biblioteca (`spotify_library_page`), búsqueda de pistas, selector de listas, dispositivo local (Premium); «Reproductor Now Playing completo» (false); al entrar en zen puede auto-reproducir la lista de foco y pausar al salir. YouTube Music: flujo de dispositivo de Google; la reproducción se abre en YT Music. Medios del sistema: Windows SMTC, macOS, Linux MPRIS, Android; no web.
- **Dónde aparece**: barra «Now Playing» en el pie del sidebar (mini o expandida), panel derecho de Spotify, tarjetas de bloque `spotify`/`systemMedia`, widget `music` de Inicio, píldora en modo zen.
- **Reglas y casos límite**: la barra aparece solo si hay proveedor activo o medio disponible.
- **Dependencias**: cuentas de terceros; token de Spotify con intercambio vía backend.
- **Fuente**: §29 l. 1559-1574; código `media_playback_router.dart`.
- **En la reescritura**: «Spotify, YouTube Music, media del sistema» F7 (reproductor en el pie del sidebar: F2).

## I4. Calendario, tiempo y RSS

- Calendario: **no hay** integración con calendarios externos; solo exporta tareas a `.ics` y el widget de mes local. Tiempo: Open-Meteo, ciudad escrita (`weatherCity`), sin clave ni geolocalización. RSS y Libros: **stubs** («próximamente»).
- **Fuente**: FEATURES.md §48 (los describe como funcionales); código.
- **En la reescritura**: «Calendario, tiempo (weather), RSS» F7: el plan hereda una promesa que la app antigua no cumplía.

## I5. Puente HTTP local y aprobación de apps

- **Qué hace**: servidor HTTP en `127.0.0.1:45831` (puerto fijo, siempre activo, solo bucle local) para que apps externas envíen Markdown/bloques a la libreta; el mismo puerto aloja `/mcp`.
- **Opciones y valores por defecto**: versión de integración `2` (contenido cifrado AES-256-GCM obligatorio en `/imports/markdown`, `/imports/json`, `PATCH /pages/{id}`) y `1` (legado, texto plano). Cabeceras obligatorias `X-Folio-App-Id/Name/Version` y `X-Folio-Integration-Version`. Flujo: `POST /session/start` (alias `/session/new`, `/start`) → abrir el `deepLink` `folio://import?session=…&nonce=…&appId=…&appName=…&appVersion=…&integrationVersion=…` → sondear `GET /health` o `/app` (`/status`) → `POST /imports/markdown` con `Authorization: Bearer <nonce>`. Modos: `newPage`, `replaceCurrentPage`, `appendToCurrentPage`. Otros: `PATCH /pages/{id}` (solo la app que importó la página), `GET /pages` (solo páginas importadas por esa app), catálogo de emojis propio por app (`/app/custom-emojis`, GET/PUT/PATCH/DELETE), `POST /imports/json` (25 tipos de bloque admitidos). Sesiones de 300 s; carga máxima limitada (valor no documentado); errores `INVALID_PAYLOAD`, `UNAUTHORIZED`, `VAULT_LOCKED`, `PAYLOAD_TOO_LARGE`, `APP_NOT_APPROVED`, `UNSUPPORTED_INTEGRATION_VERSION`, `PAGE_NOT_FOUND`, `FORBIDDEN`, `SESSION_MISMATCH`, `NO_ACTIVE_SESSION`.
- **Dónde aparece**: diálogo de aprobación al primer uso de una `appId` (o al cambiar la versión de integración; un cambio solo de versión de app no pregunta); Ajustes > Integraciones > «Conexiones activas» con revocar. Sin secreto compartido.
- **Reglas y casos límite**: libreta bloqueada = rechazo sin escribir nada. Cubre en Markdown: encabezados, párrafos, listas, tareas, citas, alertas GitHub (NOTE, TIP, IMPORTANT, WARNING, CAUTION), código (incl. diff), Mermaid, tablas básicas, imágenes. El `docs\` cita `run2doc_bridge` (puerto 45832) y MCP en 45833; el código los unificó en 45831 (los comentarios antiguos quedan).
- **Dependencias**: ninguna (local); Windows: protocolo `folio://` registrado en el registro de usuario.
- **Fuente**: §29 l. 1575-1585; `LOCAL_HTTP_API.md`.
- **En la reescritura**: «Puente HTTP local y Run2Doc» y «Gestión de aplicaciones aprobadas» F7; enlaces profundos `folio://` F3 (el plan los pone en F3; el contrato de importación se acopla a F7).

## I6. Tienda de extensiones `.folioapp`

FEATURES.md §54 la describe; **no existe en el código** (ni `features\app_store` ni `services\app_store`). Ver diferencias.
