# Colaboración y compartir

Fuente: FEATURES.md §21 (l. 661-696), parte de §25 (compartir libreta, l. 1142-1156), §17 (medios de sala). Código: `lib\services\collab\`, `workspace_page_collab.dart`, `collaboration_sheet.dart`, `vault_share_sheet.dart`, `folio_cloud_vault_share.dart`, `lib\crypto\collab_e2e_crypto.dart`, `vault_share_crypto.dart`.

## C1. Salas de colaboración en tiempo real

- **Qué hace**: una página puede tener una sala cifrada extremo a extremo con edición compartida y chat.
- **Opciones y valores por defecto**: crear/unirse por código (`joinCode`); clave de sala AES-256-GCM envuelta (`wrappedRoomKey`, `e2eV: 1`) y abierta con el código normalizado; invitar y quitar miembros, cerrar sala. Sin sala se muestra el botón «Colaboración en vivo» en la barra; con sala existe un panel flotante abajo a la derecha (360x480, ancho 280-720, alto 320-85 % de la ventana) que **empieza plegado** (botón flotante con icono de grupo). En móvil: hoja inferior.
- **Dónde aparece**: botón «Colaboración en vivo» / «Ocultar panel de colaboración» (solo con sesión Folio Cloud y página sin sala); panel junto al de Quill.
- **Reglas y casos límite**: transporte: STOMP/WebSocket `/ws/collab` en modo Spring (único hoy; el relato de Firestore y el sondeo de Windows son históricos); sin CRDT (gana la última escritura por `contentVersion`); validación de actualizaciones en servidor. **El chat de sala (mensajes cifrados E2E, contador de no leídos) no está disponible en modo Spring** (`collab_chat_spring_unavailable`). Medios cifrados (AES-256-GCM) con subida/descarga por proxy de almacenamiento y caché local; límite de medios de colaboración 80 MiB (servidor). Requiere entitlement `realtimeCollab`. El spike `COLLAB_CRDT.md` propone Yjs: investigación, no implementada.
- **Dependencias**: Folio Cloud (cuenta, plan con colaboración), WebSocket.
- **Fuente**: §21; docs del backend.
- **En la reescritura**: «Salas en tiempo real y chat» y «Medios cifrados de sala» F7 (el plan cita chat: en la app actual no funciona con el backend vigente).

## C2. Compartir libreta completa

- **Qué hace**: dos vías: enlace público de solo lectura y editores invitados.
- **Opciones y valores por defecto**
  - Enlace público: «Activar enlace público» (gate `publishWeb`); URL `/s/{token}` en `https://folio.com.es` (o `https://beta.folio.com.es`); la web monta la misma app en solo lectura; «Copiar enlace», «Actualizar ahora». Aviso: el contenido del enlace se guarda **en claro** en el servidor.
  - Invitar a editar: por correo de Folio Cloud + código E2E; el invitado ve la libreta en «Compartidas conmigo», puede editar pero no eliminar (solo abandonar); sync vía el device-sync del propietario; miembros y «Aceptar invitación» (id + código).
- **Dónde aparece**: menú de libreta del sidebar («Compartir libreta»), hoja `VaultShareSheet`.
- **Reglas y casos límite**: el abandono de una libreta compartida: no documentado.
- **Dependencias**: Folio Cloud.
- **Fuente**: §25 l. 1142-1156.
- **En la reescritura**: «Compartir libreta (enlace, editor)» F7.

## C3. Publicación web de páginas

- **Qué hace**: exporta una página a HTML y la publica en una URL pública.
- **Opciones y valores por defecto**: acción «Publicar en la web» (diálogo con slug sugerido del título: máx. 48, minúsculas y guiones; «Letras, números y guiones. Quedará en la URL pública.»); snackbar «Publicado: {url}»; lista «Folios publicadas» en Ajustes con despublicar y copiar enlace.
- **Dónde aparece**: barra superior (con página) y Ajustes > Cuenta Folio Cloud > Plan y sync.
- **Reglas y casos límite**: requiere `canPublishToWeb` (el plan gratuito no); API `POST/PUT/DELETE/GET /api/v1/published-pages`.
- **Dependencias**: Folio Cloud.
- **Fuente**: §25 l. 1136-1141.
- **En la reescritura**: «Publicación web de páginas» F7.
