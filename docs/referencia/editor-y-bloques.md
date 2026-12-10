# Editor y bloques

Fuente general: FEATURES.md §2 (l. 126-156), §3 (157-234), §11-§14 (417-501), §16 (532-541), §38 (1778-1804), §41 (1859-1867). Código: `lib\features\workspace\editor\`, `lib\models\`.

## E1. Comportamiento general del editor

- **Qué hace**: editor de bloques propio (no un widget de terceros). Cada página es una lista de bloques; siempre hay al menos un bloque (y un párrafo vacío final, el «centinela», para poder hacer clic y escribir).
- **Opciones y valores por defecto**
  - `enterCreatesNewBlock` (global, defecto **true**): `Enter` crea bloque; si es false, `Enter` inserta salto de línea y `Ctrl/Cmd+Enter` crea bloque. `Shift+Enter` siempre es salto de línea.
  - Ancho del contenido del editor (global, defecto 1080 px, rango 840-1400, pasos de 20; modo zen fija 740). No hay ancho, fuente ni portada por página.
  - Modo solo lectura (`readOnlyMode`): quita los controles de edición. Se aplica en móvil vertical sin modo edición, vistas de historial y vista pública.
- **Dónde aparece**: superficie central del workspace.
- **Reglas y casos límite**
  - Enter al final de un bloque `bullet`/`numbered`/`todo` repite el tipo (el todo sin marcar); en el resto crea párrafo; en medio divide el bloque conservando la sangría. En `code`, `mermaid` y `equation` Enter no se intercepta. No se encontró regla «Enter en elemento vacío sale de la lista» (código: añade otro elemento vacío).
  - `Backspace` al inicio: bloque vacío (y más de uno) se elimina y el cursor pasa al final del anterior; con texto intenta fusionar con el anterior (`mergeBlockUp`) salvo en tipos no fusionables: image, table, database, kanban, canvas, mermaid, bookmark, embed, audio, video, file, divider, toc, breadcrumb, child_page, template_button, column_list, toggle, meeting_note; `code` solo con `code`, `equation` solo con `equation`.
  - `Tab`/`Shift+Tab`: sangría 0 a 3 en cualquier bloque.
  - Split y merge borran `richTextDeltaJson` de los bloques afectados (el Markdown es la fuente de verdad).
  - Numeración de listas numeradas: cuenta bloques `numbered` consecutivos al mismo nivel; se reinicia al romperse la secuencia o bajar de nivel.
  - El marcado de un `todo` solo funciona en tipo `todo` y no en solo lectura.
  - Cambiar de tipo (`changeBlockType`) limpia o convierte datos: de image a otro tipo se borra el texto y se elimina el adjunto huérfano; embed/bookmark pasan su URL al texto; table a database convierte; task a otro tipo vacía el texto; code por defecto `dart`; equation `E = mc^2`.
  - Antes de bloquear o navegar se vuelca a la sesión todo lo pendiente con debounce (cierre de ventana de pérdida de datos).
- **Dependencias**: ninguna externa.
- **Fuente**: §2 l. 126-145; código `block_editor_state.dart`, `block_row_registry.dart`, `app_settings.dart`.
- **En la reescritura**: fase 4, tanda 1 (centinela, solo lectura, dividir/unir, sangría, deshacer, hecho en parte: ver plan §2). Regla de «Enter» configurable: no figura en el plan.

## E2. Controles de bloque

- **Qué hace**: botones compactos al estilo Notion: `BlockButton` (primary/secondary/tertiary/destructive, radio 12), barra de acciones bajo el bloque (`FolioBlockToolbar`: database, columnas...), botones «+» de la tabla (columna a la derecha, fila abajo, menú de esquina para pegar/eliminar) y asa de redimensionado en la esquina inferior derecha para medios.
- **Opciones y valores por defecto**: el asa cambia `imageWidth` (0,2-1,0) en image, video, embed, file, spotify; `bookmark` ocupa siempre el ancho completo (sin asa).
- **Dónde aparece**: dentro de cada bloque; los de hover solo en escritorio nativo (en táctil/web siempre visibles).
- **Reglas y casos límite**: el arrastre usa el ancho completo de la fila como referencia.
- **Dependencias**: ninguna.
- **Fuente**: §2 l. 146-153; `lib\app\folio_block_controls.dart`.
- **En la reescritura**: no figura en el plan (solo «Imagen redimensionable»).

## E3. Catálogo de tipos de bloque y selector

- **Qué hace**: 31 tipos en el menú `/` y en el selector de tipo; el selector es un diálogo centrado en escritorio y una hoja inferior en móvil (`BlockTypePickerDialog/Sheet`). Secciones del selector (código): «Texto básico», «Listas», «Multimedia y datos», «Avanzado y diseño», «Integraciones».
- **Opciones y valores por defecto**

| Sección | Clave: etiqueta |
|---|---|
| Texto básico | paragraph «Texto», child_page «Folio» (subpágina enlazada), h1/h2/h3, quote «Cita», divider «Divisor», callout «Bloque destacado» (icono emoji) |
| Listas | bullet, numbered, todo (anidables), toggle «Desplegable» |
| Multimedia y datos | image, bookmark, video, audio, meeting_note, code, file «Archivo / PDF», table, database (beta), kanban, drive «Archivo Drive» |
| Avanzado | equation (LaTeX), mermaid, toc, breadcrumb, template_button, column_list «Columnas», canvas «Lienzo infinito» |
| Integraciones | embed «Incrustado web» (+ `spotify` y `systemMedia` en el código) |

  - Tipos que el modelo admite pero el selector no lista: `task` (tarea enriquecida; se crea desde Kanban, captura rápida o cambio de tipo). El código añade además `spotify` («Spotify») y `systemMedia` («Pista (media del sistema)») al selector: FEATURES.md dice 31 tipos y no los cuenta.
  - Campos del bloque (`lib\models\block.dart`): id, type, text, richTextDeltaJson, checked, expanded (defecto false), codeLanguage, codeWrap, depth (0-3), icon (callout), url, imageWidth (0,2-1,0), appearance, campos `meetingNote*`, syncGroupId, aiGenerated.
- **Dónde aparece**: menú `/`, convertir bloque, botón «Añadir bloque» de la barra superior.
- **Reglas y casos límite**: los bloques con `aiGenerated` muestran icono que se limpia al editar a mano.
- **Dependencias**: según tipo (ver E4).
- **Fuente**: §3 l. 157-234; `block_type_catalog.dart`, `BLOCK_TYPES_AUDIT.md`.
- **En la reescritura**: Editor/F4 enumera casi todos; `spotify`/`systemMedia` en F7; `drive` en F4. El plan sitúa los tipos por tandas (§4 fase 4).

## E4. Tipos especiales: datos y reglas

Tabla de variantes (datos tomados del código salvo indicación):

| Tipo | Datos y reglas | Fuente |
|---|---|---|
| table | JSON `{v:1,cols,cells[]}`; por defecto 2x2; máx. 32 columnas x 200 filas al pegar; sin fila de cabecera; celdas de texto multilínea; menú: pegar del portapapeles (tab o coma), quitar fila/columna (quita la **última**, mínimo 1); convertible a database | `table_block_editor.dart` |
| database (beta) | esquema v6; 14 tipos de propiedad (text, number, select, multiSelect, date, checkbox, url, email, phone, files, relation, rollup, formula, aiGenerated); vistas table/list/board/calendar/gallery/timeline; filtros anidados and/or; órdenes múltiples; galería 1-6 columnas; timeline día/semana/mes; defecto: Nombre, Estado (Pendiente/En curso/Hecho), Fecha y vistas Tabla, Lista, Tablero, Calendario; rollup (count, percent_checked, sum, avg, min, max); fórmulas (~35 funciones); vista bloqueable «Editable/Bloqueada» | `database_block_editor.dart`, `folio_database_data.dart` |
| column_list | `{v:2,columns}`; 2 o 3 columnas (defecto 2); cada columna al menos un bloque; bloques internos permitidos: paragraph, h1-3, bullet, numbered, todo, quote, callout, code, equation, divider; ids deduplicados al cargar | `folio_columns_data.dart` |
| toggle | `{v:1,title,body}`; cuerpo de texto plano (no bloques anidados), 2-8 líneas; `expanded` por defecto false; el texto antiguo plano se conserva como cuerpo | `folio_toggle_data.dart` |
| template_button | `{v:1,label,blocks[]}` (defecto «Plantilla»); al pulsar clona los bloques con ids nuevos tras el botón | `folio_template_button_data.dart` |
| toc / breadcrumb | toc: lista de encabezados con sangría 12 px por nivel, clic = scroll; breadcrumb: ancestros por `parentId`, clicables | |
| code | 32 lenguajes (dart por defecto), `codeWrap` por bloque, fuente monoespaciada 13,5; ver lista en `code_block_languages.dart` | |
| equation | LaTeX; semilla `E = mc^2` | |
| mermaid | fuente editable + vista previa; error inline localizado (detalles de edición: no documentado) | |
| bookmark | título en `text`, URL en `url`; título de la web (`og:title` o `<title>`, timeout 6 s, YouTube por oEmbed) | `link_title_fetch.dart` |
| embed | URL en `url`; solo http/https; WebView2 en Windows, `webview_flutter` en Android/iOS/macOS; en Linux/web, enlace de reserva; altura 200-560 | `folio_embed_webview.dart` |
| drive | JSON con carpetas visuales y entradas; vista grid/list; tipo por extensión; única página con arrastrar-soltar de ficheros; pantalla propia `DrivePage` con conmutador al editor clásico; ancho completo | `folio_drive_data.dart`, `drive_page.dart` |
| kanban | ver E5 | |
| canvas | ver E6 | |
| task | ver `inicio-y-tareas.md` | |
| meeting_note | ver `reuniones.md` | |
| spotify / systemMedia | tarjeta de pista; ver `integraciones.md` | |

- **Fuente**: FEATURES.md §3; código indicado.
- **En la reescritura**: «Base de datos», «Bloques de columnas», «Bloque Drive y página Drive» figuran en F4; no se menciona el motor de fórmulas ni las seis vistas de database.

## E5. Tablero Kanban (`kanban`)

- **Qué hace**: una página con un bloque `kanban` se abre como vista de tablero (`KanbanBoardPage`) en ancho completo (ignora el ancho del editor, columnas mín. 260 px con scroll horizontal); un banner permite pasar al editor clásico. Las tarjetas son bloques `task`.
- **Opciones y valores por defecto**: columnas por defecto «Por hacer», «En progreso», «Hecho» (`todo`/`in_progress`/`done`; configurables con id, título, color); `includeSimpleTodos` = true; vistas tablero/lista/cuadrícula/línea de tiempo; integraciones por tablero (Jira, YouTrack, Trello, GitHub, GitLab: sourceId, autoImport, createOnQuickAdd).
- **Dónde aparece**: abrir la página; sin tablero no hay «Tarea rápida» en el sidebar.
- **Reglas y casos límite**: «Añadir tarea» y «+» de columna crean un borrador (`FolioTaskData.defaults`) y abren el panel de detalle (sin diálogo de creación); el selector de estado sigue las columnas del **primer** kanban de la página (aviso si hay varios); tarjetas bloqueadas: título rojo y tachado, no arrastrables.
- **Dependencias**: integraciones externas opcionales.
- **Fuente**: §3 l. 195-216; `kanban_board_page.dart`, `folio_kanban_data.dart`.
- **En la reescritura**: F4 tanda 3 («Kanban»).

## E6. Lienzo infinito (`canvas`)

- **Qué hace**: al abrir una página con bloque `canvas` se muestra `CanvasPage` a pantalla completa (conmutador «editor clásico»). Pan y zoom ilimitados, nodos, conectores y trazos.
- **Opciones y valores por defecto**: nodos text/shape/image/folioBlock/frame; formas rectángulo/elipse/rombo/triángulo; aristas recta/curva/flecha/bezier; trazos bolígrafo/rotulador (+ borrador); grupos, rotación, bloqueo; 4 plantillas (Mapa mental, Diagrama de flujo, User journey, SWOT); exportación PNG/SVG/PDF (código). Persistencia con debounce de 500 ms en `block.text`.
- **Dónde aparece**: sección «Avanzado» del selector.
- **Reglas y casos límite**: más de un bloque canvas en una página muestra aviso y se usa el primero.
- **Dependencias**: ninguna.
- **Fuente**: §41 l. 1859-1867; `lib\features\workspace\canvas\`.
- **En la reescritura**: F4 tanda 3 («Lienzo infinito»).

## E7. Selección múltiple, arrastrar y duplicar

- **Qué hace**: clic selecciona un bloque; `Ctrl/Cmd+clic` alterna; `Shift+clic` selecciona rango; arrastre con ratón selecciona. Las acciones del menú contextual (duplicar, eliminar, mover) actúan sobre todos. La selección se limpia al cambiar de página o hacer clic fuera. Reordenar con `ReorderableListView` (el foco vuelve al bloque que lo tenía). Duplicar con `Ctrl+D`, menú contextual «Duplicar» o comando `/` «Duplicar bloque anterior»; en multiselección clona todos tras el último con ids nuevos.
- **Opciones y valores por defecto**: ninguna configurable.
- **Dónde aparece**: menú contextual del bloque, atajos.
- **Reglas y casos límite**: el clon copia `richTextDeltaJson` pero **no** `syncGroupId` (queda independiente).
- **Dependencias**: ninguna.
- **Fuente**: §11-§13 l. 417-456; correcciones l. 2562-2609.
- **En la reescritura**: F4 tanda 1 («Selección múltiple», «Arrastrar y soltar», «Duplicar bloques»); el plan las marca pendientes.

## E8. Apariencia de bloques

- **Qué hace**: color de texto, color de fondo y tamaño de fuente por bloque, para bloques de texto enriquecido.
- **Opciones y valores por defecto**: roles de color de texto `default`, `subtle`, `primary`, `secondary`, `tertiary`, `error`; de fondo `none`, `surface`, `primary`, `secondary`, `tertiary`, `error` (con alfa fijo 62-72 %); tamaño S/M/L/XL. Factores: FEATURES.md dice 0,85/1,00/1,15/1,30; el código usa 0,9/1,0/1,15/1,3 con rango válido 0,85-1,45. Defecto M.
- **Dónde aparece**: botón paleta de la barra flotante; hoja inferior con vista previa en vivo y «Restablecer».
- **Reglas y casos límite**: aplica a paragraph, h1-3, bullet, numbered, todo, quote, callout. Los colores son roles del tema (no valores fijos).
- **Dependencias**: tema activo.
- **Fuente**: §14 l. 457-501; `block.dart`.
- **En la reescritura**: F4 («Apariencia de bloque»). Decisión abierta: color de texto en línea no cabe en Markdown (plan §7).

## E9. Bloques sincronizados

- **Qué hace**: un bloque puede compartir contenido con copias en otras páginas mediante `syncGroupId`; editar uno propaga a todos.
- **Opciones y valores por defecto**: menú contextual del bloque: `sync_create`, `sync_insert`, `sync_unsync`. Insignia con icono de sincronización y contador del grupo.
- **Dónde aparece**: menú contextual y fila del bloque.
- **Reglas y casos límite**: al perder el foco se propaga (`updateBlockTextFull`); desvincular no borra el contenido; duplicar un bloque no hereda el grupo.
- **Dependencias**: ninguna.
- **Fuente**: §38 l. 1778-1804; `block.dart`, `vault_session.dart`.
- **En la reescritura**: modelo en F1; marcas en F4 tanda 1.

## E10. Deshacer y rehacer por página

- **Qué hace**: pilas independientes por página, en memoria.
- **Opciones y valores por defecto**: 100 pasos por página; la escritura continua se agrupa en ventanas de 900 ms; se omite una captura si el contenido es idéntico; una edición nueva borra la pila de rehacer. Atajos: `Ctrl+Z`, `Ctrl+Shift+Z`/`Ctrl+Y` (fijos, no remapeables). También hay deshacer por turno de Quill.
- **Dónde aparece**: botones «Deshacer (Ctrl+Z)» y «Rehacer (Ctrl+Y)» en el menú «Más acciones» de la barra superior.
- **Reglas y casos límite**: se vacían al bloquear y al cambiar de libreta.
- **Dependencias**: ninguna.
- **Fuente**: §16 l. 532-541; `vault_session.dart` (`_maxUndoStepsPerPage`).
- **En la reescritura**: F1 (modelo del núcleo) y F4 (hecho en parte).
