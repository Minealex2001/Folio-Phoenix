# Inicio (Home) y tareas

Fuente: FEATURES.md §31 (l. 1594-1608), §42 (1868-1922), §43 (1923-1961), §48 (2233-2284), tareas en §3 (217-228). Código: `workspace_home_view.dart`, `lib\models\folio_task_data.dart`, `lib\services\tasks\`, `vault_task_hub_page.dart`, `task_details_panel.dart`, `lib\widget_catalog\`.

## H1. Pantalla de inicio (Home)

- **Qué hace**: vista central cuando no hay página abierta; saludo, reloj y módulos ordenables.
- **Opciones y valores por defecto** (globales, en la plantilla del dashboard)
  - «Abrir al inicio» (`workspaceOpenToHome`, defecto **false**): tras desbloquear no restaura la última página.
  - Saludo según la hora (mañana/tarde/noche/madrugada), fecha larga y hora; opciones del reloj: 12/24 h (`workspaceHomeClock24Hour`, defecto false = 12 h), mostrar segundos (false), mostrar zona horaria (false).
  - Columnas (`workspaceHomeColumnLayout`): `auto` (defecto; dos columnas si ancho ≥880 px y no compacto), `single`, `dual` (umbral 640 px). Ancho máximo ~1040 px en dos columnas y ~600 en una.
  - Módulos, todos visibles por defecto (`workspaceHomeShow*` = true): izquierda por defecto `folio_cloud`, `vault_status`, `onboarding`, `whats_new`, `search`, `root_pages`, `mini_stats`, `recents`; derecha `tasks`, `quick_actions`, `tip`, `create_page`. Se pueden reordenar y ocultar desde la hoja «personalizar» (icono de ajustes en la cabecera).
- **Dónde aparece**: es la vista cuando no hay página seleccionada; transición animada.

| Módulo | Contenido |
|---|---|
| folio_cloud | tarjeta rápida si hay sesión (y, 14 días, tarjeta de invitado descartable sin plan) |
| vault_status | estado/resumen de la libreta |
| onboarding | bienvenida y lista «Primera semana» (incluye paso opcional de Folio Cloud) |
| whats_new | novedades de versión (se descarta por versión) |
| search | filtra páginas recientes por título; Enter o icono abre la búsqueda global con la consulta |
| root_pages | hasta 8 páginas raíz como chips |
| mini_stats | número de páginas y tareas próximas |
| recents | visitas recientes (se guardan 12 por libreta) |
| tasks | tareas con vencimiento en 14 días, franja semanal de conteos, chip «preguntar a la IA» si Quill está activo |
| quick_actions | ajustes, vista de grafo, plantillas, bloquear, sync de dispositivos, tarea rápida, hub de tareas, carpeta raíz, importar Markdown |
| tip | consejo del día (12 textos rotativos por fecha) |
| create_page | botón principal «Crear folio» |

- **Reglas y casos límite**: adaptado a compacto/móvil. Un dashboard alternativo con rejilla y arrastrar y soltar existe (ver H5).
- **Dependencias**: tarjeta Cloud requiere sesión.
- **Fuente**: §42.
- **En la reescritura**: «Home (inicio) básica» F3 (saludo, recientes, tareas próximas, accesos rápidos); «Catálogo de widgets y rejilla de Home» F6. La personalización de módulos y el reloj no figuran.

## H2. Bloque `task` (tarea enriquecida)

- **Qué hace**: tarjeta de tarea guardada como JSON `FolioTaskData` (v4) en `block.text`.
- **Opciones y valores por defecto**: título; estado `todo`/`in_progress`/`done`; columna; tarea padre (subtareas); bloqueada + motivo (bloqueada: título rojo y tachado, no arrastrable); prioridad (de «lowest» a «highest»; el desplegable la muestra en inglés); descripción; inicio y vencimiento (YYYY-MM-DD, con hora opcional THH:MM); recurrencia diaria/semanal/mensual/anual o `recurringRule` (RRULE con prefijo `FREQ=`); recordatorio (`reminderEnabled`, defecto **false**); tiempo dedicado; estimado; story points; etiquetas (máx. 64); asignado; propiedades personalizadas (máx. 32); dependencias (máx. 32); instantáneas de integraciones (jira, youtrack, trello, github, gitlab); campos de IA.
- **Dónde aparece**: en el editor (casilla, barra rápida, vista expandida), en el tablero Kanban, hub de tareas y el panel de detalle (diálogo lateral de 420 px con pantalla completa opcional, o hoja inferior en compacto; campos: título, descripción, prioridad, estado/columna, bloqueo, fechas, repetición, campana de recordatorio, tiempo, secciones de proveedor; botones borrar, pantalla completa, abrir Quill).
- **Reglas y casos límite**: no está en el menú `/`; `advanceRecurrence` devuelve una copia en `todo` con la fecha avanzada conservando la hora. Subtareas con `parentTaskId` se omiten en la lista principal.
- **Dependencias**: ninguna.
- **Fuente**: §3 l. 217-228; código.
- **En la reescritura**: «Tareas enriquecidas», «Recordatorios y recurrencia» F4 tanda 3.

## H3. Hub de tareas de la libreta

- **Qué hace**: lista todas las tareas de la libreta sin necesitar un Kanban (bloques `task` y, opcionalmente, `todo`).
- **Opciones y valores por defecto**: filtros `all`, `active` (Pendientes, **defecto**), `done`, `dueToday`, `next7Days`, `overdue` (solo `task`), `noDueDate`; búsqueda por título, página, etiqueta y asignado; interruptor «Incluir checklists» (activado). Orden por vencimiento y título, sin fecha al final.
- **Dónde aparece**: botón «Todas las tareas» en el sidebar (con la libreta desbloqueada) y en acciones rápidas de Inicio.
- **Reglas y casos límite**: acciones: abrir página y bloque, mover a otra página, marcar hecho; exporta `folio-tasks.ics` (solo `task`, eventos de día completo; no web).
- **Dependencias**: ninguna.
- **Fuente**: §43 y código.
- **En la reescritura**: «Hub de tareas de la libreta» F4 tanda 3. La exportación `.ics` no figura.

## H4. Captura rápida de tarea y recordatorios

- **Qué hace**: `Ctrl+Shift+T` (remapeable) o botón «Tarea rápida» crea un borrador `task` en la primera columna del tablero y abre el panel de detalle.
- **Opciones y valores por defecto**: no hay cuadro de texto: el parser NLP `TaskQuickCaptureParser` existe pero **no tiene llamadas** (sin uso). Ajustes > Libreta > «Tareas (captura rápida)»: «Bandeja de tareas» (página destino; por defecto sin definir) y «Alias de destino» (etiqueta a página), por libreta. Recordatorios: `TaskReminderService` revisa cada hora los `task` con recordatorio, no hechos y con fecha (solo la fecha, ignora la hora): «Tarea vencida» y «Tarea para hoy», cuerpo «página: tarea». Notificación nativa solo si `windowsNotificationsEnabled` (defecto false).
- **Dónde aparece**: sidebar (botón visible solo si existe una página con Kanban), atajo.
- **Reglas y casos límite**: sin ninguna página con Kanban no hace nada; con varias pide elegir. El borrador persiste aunque se cancele.
- **Dependencias**: notificaciones del SO (Windows, macOS, Linux).
- **Fuente**: §31; código (contradice la descripción del NLP).
- **En la reescritura**: «Captura rápida de tarea» y «Notificaciones nativas» F4/F3.

## H5. Catálogo de widgets y dashboard (Home personalizable)

- **Qué hace**: widgets enchufables en una rejilla con arrastrar y soltar y plantillas de dashboard.
- **Opciones y valores por defecto**: 29 plugins registrados; reales: activity, agenda, ai, bookmarks, calendar (mes local, semana empieza en lunes configurable), clock, create_page, daily_notes, database_view, favorite_page, folio_cloud, github, habits, mini_stats, music, onboarding, quick_actions, recents, root_pages, search, tasks, tip, vault_status, weather (Open-Meteo, ciudad escrita por el usuario, sin geolocalización ni clave), whats_new, daily-brief. **Stubs («próximamente»): `rss` y `books`** (FEATURES.md los describe como funcionales). Plantillas de dashboard: Developer, Writer, Research, Student, Planning, Gaming (Ajustes > Personalización). Se activa desde el botón «Editar inicio (beta)».
- **Dónde aparece**: pantalla de inicio en modo edición.
- **Reglas y casos límite**: el widget de agenda no tiene calendario externo (no hay integración con Google/Outlook).
- **Dependencias**: widgets de GitHub, tiempo, música usan servicios externos.
- **Fuente**: §48 l. 2233-2284; código.
- **En la reescritura**: F6 (decisión abierta §7: mantener, rediseñar o descartar).
