# Formato, menús del editor y atajos

Fuente: FEATURES.md §4 (l. 235-256), §5 (257-296), §6 (297-322), §7 (323-339), §8 (340-365), §9 (366-388), §10 (389-416). Código: `folio_text_format.dart`, `block_editor_state.dart`, `lib\app\folio_in_app_shortcuts.dart`.

## F1. Texto enriquecido (Quill) y formatos en línea

- **Qué hace**: los bloques paragraph, h1-h3, quote, callout, bullet, numbered, todo y toggle se editan con un editor WYSIWYG. El texto visible es Markdown en línea; el documento Quill se guarda además como Delta en `richTextDeltaJson` (persistencia dual).
- **Opciones y valores por defecto**: formatos en línea: negrita `**x**`, cursiva `_x_`, subrayado `<u>x</u>`, tachado `~~x~~`, código `` `x` ``, enlace `[etiqueta](url)`. Además (código, barra flotante): color de texto, color de fondo, resaltar, títulos 1/2/3, listas, cita, sangría, limpiar formato.
- **Dónde aparece**: en el propio bloque.
- **Reglas y casos límite**: debounce de 200 ms al editar y vuelco inmediato al perder el foco; si `block.text` cambia por fuera (deshacer, sync, IA) el documento Quill se reconcilia. Solo 32 de 1.433 bloques reales muestreados traían Delta (plan §3).
- **Dependencias**: `flutter_quill` 11.5.1 (no aplica a Rust).
- **Fuente**: §4; correcciones l. 2562-2609.
- **En la reescritura**: «Formato en línea» F4 tanda 1; conversión de `richTextDeltaJson` F1; decisión abierta sobre formato no expresable en Markdown.

## F2. Barra de formato flotante

- **Qué hace**: aparece sobre la selección en un bloque WYSIWYG; con scroll horizontal y flechas si no cabe.
- **Opciones y valores por defecto**: bloques Quill: deshacer, rehacer, negrita, cursiva, subrayado, tachado, código en línea, enlace, quitar enlace, color de texto, color de fondo, resaltar, título 1/2/3, lista con viñetas/numerada/de tareas, cita, aumentar/reducir sangría, limpiar formato, «Preguntar a Quill sobre la selección» (abre el menú de comandos de IA). Bloques toggle: barra Markdown con paleta (apariencia del bloque), B, I, U, código, tachado, enlace (diálogo URL + etiqueta), @página, @usuario, @fecha, matemáticas en línea `\( \)`.
- **Dónde aparece**: sobre la selección; oculta en solo lectura y con los menús `/` o `@` abiertos.
- **Reglas y casos límite**: @usuario y @fecha figuran como «opcionales» en FEATURES.md; no se verificó su comportamiento.
- **Dependencias**: ninguna (la acción de Quill requiere IA activada).
- **Fuente**: §5.
- **En la reescritura**: «Formato en línea y barra flotante» F4 tanda 1.

## F3. Menú `/`

- **Qué hace**: al escribir `/` al principio de un bloque de texto compatible (paragraph, h1-3, bullet, numbered, todo, toggle, quote, callout) aparece la lista de tipos y comandos.
- **Opciones y valores por defecto**: filtro por subcadena sin distinguir mayúsculas sobre clave, etiqueta y pista (sin alias); orden por uso reciente y luego catálogo; navegación `↑`/`↓`, `Enter`, `Esc`. Comandos: `cmd_insert_date` (fecha actual con el idioma), `cmd_mention_page`, `cmd_duplicate_prev`, `cmd_turn_into`; comandos de Quill (resumir, continuar, explicar, action items, lista de tareas, mapa mental, tabla, mejorar redacción, traducir); `/ai palabra`; plantillas inteligentes: «Reunión», «Sprint», «Roadmap».
- **Dónde aparece**: popup flotante junto al cursor.
- **Reglas y casos límite**: solo se abre si el bloque empieza por `/` sin espacios (salvo la forma `/ai ...`). El historial de recientes está acotado (`_trimSlashRecents`, límite no documentado).
- **Dependencias**: comandos de IA requieren Quill activado.
- **Fuente**: §6; `block_row_registry.dart`, `smart_templates\`.
- **En la reescritura**: «Menú `/` y acciones» F4 tanda 1; las plantillas inteligentes no figuran.

## F4. Menciones `@` de páginas

- **Qué hace**: `@` en un bloque de texto abre una lista de páginas filtrada por título; al confirmar inserta `[@Título](folio://open/<pageId>) `.
- **Opciones y valores por defecto**: orden por relevancia: coincidencia exacta, prefijo, contiene. Teclas `↑`/`↓`/`Enter`/`Esc`.
- **Dónde aparece**: panel flotante `BlockEditorInlineMentionList`.
- **Reglas y casos límite**: solo páginas activas (no en papelera). Se dispara con palabra que empieza por `@` sin `[ ] ( )`. Las menciones alimentan retroenlaces y el grafo; en el chat de Quill llevan la etiqueta «Mención de IA - analiza contenido de esta página».
- **Dependencias**: ninguna.
- **Fuente**: §7.
- **En la reescritura**: «Menciones `@` de páginas» F4; retroenlaces F1.

## F5. Atajos de teclado del editor

| Atajo | Acción |
|---|---|
| `Ctrl/Cmd+Z` / `Ctrl+Shift+Z`, `Ctrl+Y` | deshacer / rehacer de página |
| `Ctrl/Cmd+D` | duplicar bloque |
| `Ctrl/Cmd+V` | pegado inteligente (URL, Markdown multilínea; ver `medios.md`) |
| `Tab` / `Shift+Tab` | sangrar / desangrar (0-3) |
| `Enter` / `Shift+Enter` | nuevo bloque (según ajuste) / salto de línea |
| `Backspace` al inicio | eliminar bloque vacío / fusionar con el anterior |
| `↑ ↓ Enter Esc` en menús `/` y `@` | navegar, confirmar, cerrar |

- **Opciones y valores por defecto**: estos atajos no son remapeables salvo el comportamiento de `Enter`.
- **Dónde aparece**: teclado.
- **Reglas y casos límite**: en el camino Quill, el estado real del documento manda sobre el controlador espejo (correcciones de `Backspace`).
- **Dependencias**: ninguna.
- **Fuente**: §8; código.
- **En la reescritura**: «Atajos de teclado del editor» F4.

## F6. Atajos Markdown al escribir

| Escritura | Resultado |
|---|---|
| `- ` o `* ` | bloque bullet |
| `[] ` o `[ ] ` | bloque todo |
| ```` ``` ```` o ```` ```lang ```` | bloque code (alias js, ts, sh, yml, text) |
| `# `, `## `, `### ` + texto | h1, h2, h3 |

- **Opciones y valores por defecto**: no configurables.
- **Dónde aparece**: al escribir, también al vaciar el documento Quill.
- **Reglas y casos límite**: `# ` sin texto no convierte; si `- `, `* `, `[] ` se escriben en una línea nueva dentro de un párrafo (tras `Shift+Enter`) el bloque se parte (1 elemento = 1 bloque). No hay atajo para `1. `, `> `, `---` (código).
- **Dependencias**: ninguna.
- **Fuente**: §9; `_tryMarkdownShortcut`.
- **En la reescritura**: F4 tanda 1 («`- `, `[] `, `#`, ` ``` `»).

## F7. Atajos globales remapeables (dentro de la app)

- **Qué hace**: 8 acciones con atajo configurable, guardadas en `AppSettings` (clave `folio_in_app_shortcuts_json`), no en la libreta.
- **Opciones y valores por defecto**

| Acción (etiqueta) | Defecto |
|---|---|
| Buscar en la libreta | `Ctrl+K` |
| Nueva página | `Ctrl+N` |
| Captura rápida de tarea | `Ctrl+Shift+T` |
| Abrir ajustes | `Ctrl+,` |
| Bloquear libreta | `Ctrl+L` |
| Página siguiente | `Alt+]` |
| Página anterior | `Alt+[` |
| Cerrar página actual | `Ctrl+W` |

  Fijos (no remapeables): `Ctrl+F` búsqueda directa; `F11` modo zen; `Ctrl+=`/`Ctrl+-`/`Ctrl+0` zoom de interfaz (±0,05, 0,85-1,60); `Ctrl+Alt+←/→` ancho del sidebar (±24 px); `Ctrl+Alt+Shift+flechas` tamaño del panel de Quill; botones 4/5 del ratón (ver `busqueda-navegacion-estructura.md`).
- **Dónde aparece**: Ajustes > Escritorio > «Teclado (en la app)»: por fila «Probar» y «Cambiar» (diálogo de captura, `Esc` cancela), y «Restaurar atajos por defecto».
- **Reglas y casos límite**: no hay detección de conflictos (gana la primera acción de la lista). Con foco en un campo de texto solo `Ctrl+W` queda desactivado. `Alt+[`/`Alt+]` son página adyacente en la lista, no historial. Los nombres de acción están escritos a mano en español en el código (no en ARB).
- **Dependencias**: escritorio.
- **Fuente**: §10 l. 389-405; `folio_in_app_shortcuts.dart`.
- **En la reescritura**: «Atajos remapeables» F3 (el plan dice 8: coincide). Los fijos no figuran.

## F8. Hotkeys globales del sistema

- **Qué hace**: atajo de búsqueda que funciona con la ventana fuera de foco (`HotKeyScope.system`).
- **Opciones y valores por defecto**: `enableGlobalSearchHotkey` true; combinación por defecto `Ctrl+Shift+K`; opciones: `Alt+Space`, `Ctrl+Shift+Space`, `Ctrl+Shift+K` (ajustes) y `Ctrl+Shift+F`, `Ctrl+Alt+Space` en código; si falla el registro prueba en cascada Ctrl+Shift+K, Ctrl+Shift+Space, Alt+Space. Hotkey de marcador de reunión (`Ctrl+Shift+B`, `enableMeetingBookmarkHotkey` true): **solo existe el ajuste, sin consumidor en el código**.
- **Dónde aparece**: Ajustes > Escritorio.
- **Reglas y casos límite**: muestra y enfoca la ventana y abre la búsqueda global (con minidiálogo de desbloqueo si la libreta está bloqueada).
- **Dependencias**: escritorio (`hotkey_manager`).
- **Fuente**: no figura en FEATURES.md salvo el ajuste; código `desktop_integration.dart`, `app_settings.dart`.
- **En la reescritura**: «Atajos globales del sistema» F3.
