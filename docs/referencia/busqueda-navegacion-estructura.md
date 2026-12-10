# Búsqueda, navegación y estructura de la ventana

Fuente: FEATURES.md §10 (historial de navegación, l. 406-416), §30 (1586-1593), §37 (1761-1777), §39 (1805-1836); código en `lib\features\workspace\shell\`, `search\`, `editor\command_palette\`, `graph\`, `lib\desktop\`. Complementa `interfaz-permanente.md`.

## B1. Búsqueda global

- **Qué hace**: busca en títulos y contenido de las páginas de la libreta y abre el resultado con scroll al bloque.
- **Opciones y valores por defecto**: atajo `Ctrl+K` (remapeable; en el workspace abre la paleta) y `Ctrl+F` (fijo, abre la búsqueda directa). Ámbitos (chips): «Todo», «Títulos», «Contenido», «Tareas» (solo todo/task); orden «Relevancia» o «Recientes». Todos los términos deben aparecer (AND, subcadena, sin distinguir mayúsculas). Ranking: título base 200 (+100 frase exacta, +15 si título ≤42), contenido base 100 (+50 exacta); límite de 80 resultados; debounce 150 ms. Búsquedas recientes: máximo 10, chips con X y «Borrar búsquedas recientes».
- **Dónde aparece**: diálogo con desenfoque (máx. 760x560), campo «Buscar en toda la libreta...»; también desde el campo «Buscar» del sidebar, el módulo de búsqueda de Inicio y la bandeja del sistema («Buscar»), o el hotkey global.
- **Reglas y casos límite**: teclas `↑`/`↓`, `Ctrl+↑`/`↓` con vuelta, `Enter`, `Esc`; resultado con icono por tipo de bloque, fragmento resaltado y contador de menciones (🔗 N) en coincidencias de título. Con la libreta bloqueada y llamada desde la bandeja, se pide desbloqueo mínimo. Las reuniones no tienen ámbito propio (no documentado si se buscan en transcripción). En libretas cifradas el índice vive solo en RAM.
- **Dependencias**: ninguna.
- **Fuente**: §30; código `global_search_popup.dart`, `vault_search_index`.
- **En la reescritura**: «Búsqueda global» F3 (hecha en parte con Ctrl+K e índice FTS5 en F1).

## B2. Paleta de comandos

- **Qué hace**: overlay de comandos del editor, abierto con la misma acción de búsqueda cuando hay una página abierta.
- **Opciones y valores por defecto**: comandos «Buscar en la libreta», «Crear página», «Abrir ajustes» (con su atajo) y los 9 de Quill (resumir, continuar, explicar, action items, lista de tareas, mapa mental, tabla, mejorar redacción, traducir; disponibles según bloque ancla). Filtro por subcadena sobre id/etiqueta/pista, capa de sinónimos en lenguaje natural ES/EN; orden por ejecuciones recientes de la sesión. **No lista páginas.**
- **Dónde aparece**: overlay centrado, máx. 560x560, campo «Buscar…»; «Sin resultados».
- **Reglas y casos límite**: sin editor montado (Inicio) abre directamente la búsqueda global.
- **Dependencias**: comandos de IA requieren Quill.
- **Fuente**: no figura en FEATURES.md; código.
- **En la reescritura**: «Paleta de comandos» F3 (el plan no dice que no liste páginas).

## B3. Pestañas y navegación (atrás/adelante)

- **Qué hace**: tira de pestañas tipo navegador (título del AppBar en escritorio) y historial atrás/adelante.
- **Opciones y valores por defecto**: pestaña = título (máx. 160 px, «Sin título»), X de cierre; activa con borde superior; solo si hay pestañas abiertas; sin límite de pestañas, sin menú contextual, sin reordenar, sin botón «+»; el pin existe en el modelo pero **sin interfaz**. Persistencia en la config del workspace (pestañas abiertas, activa, fijadas, zoom, paneles; debounce 400 ms). Cambiar de libreta limpia las pestañas. Botón 4 del ratón (atrás): cierra la pantalla apilada (ajustes, grafo, plantillas) o vuelve a la página/Inicio anterior; botón 5: adelante en el historial de páginas. `Alt+[`/`Alt+]` son página adyacente de la lista, no historial. El historial se inicializa al desbloquear y se vacía al bloquear o cambiar de libreta.
- **Dónde aparece**: AppBar de escritorio ≥900 px (en compacto no hay pestañas).
- **Reglas y casos límite**: cerrar la pestaña activa pasa a la última; sin pestañas, vuelve a Inicio.
- **Dependencias**: ratón con botones laterales (opcional).
- **Fuente**: §10 l. 406-416; código `workspace_tab_strip.dart`.
- **En la reescritura**: «Pestañas de páginas» y «Historial de navegación» F3.

## B4. Modo zen

- **Qué hace**: escritura sin distracciones.
- **Opciones y valores por defecto**: se activa con `F11` o el botón «Modo zen» de la barra. Oculta barra superior, sidebar (ancho 0), paneles de índice/referencias/comentarios y docks de IA y colaboración; fija el contenido a 740 px centrado. En escritorio pasa la ventana a pantalla completa del SO (estado independiente: se puede salir de pantalla completa sin salir del zen; `Esc` se sincroniza). En web/móvil solo UI.
- **Dónde aparece**: dos botones circulares flotantes arriba a la derecha («Pantalla completa»/«Salir de pantalla completa» y «Salir del modo zen»); si hay Spotify, píldora flotante abajo a la izquierda (opacidad 0,92) y opción de auto-reproducir/pausar.
- **Reglas y casos límite**: salir restaura UI y ventana.
- **Dependencias**: `window_manager`.
- **Fuente**: §37.
- **En la reescritura**: «Modo zen y pantalla completa» F3.

## B5. Vista de grafo

- **Qué hace**: grafo de enlaces y jerarquía entre páginas.
- **Opciones y valores por defecto**: relaciones: enlaces (menciones `@`, `folio://open/<id>`, bloques `child_page`) y jerarquía (padre-hijo). Layout de fuerzas en aislado con clusters por carpeta; nodos por grado; color estable por carpeta; etiquetas hasta ~250 nodos, más solo al pasar el ratón; zoom mínimo 0,015; arrastrar nodos; clic abre la página. Filtro «Incluir páginas sin enlaces» (valor por defecto no documentado). Estado vacío `graphViewEmpty`.
- **Dónde aparece**: botón «Vista de grafo» de la barra, módulo de accesos rápidos de Inicio.
- **Reglas y casos límite**: usa solo páginas activas.
- **Dependencias**: ninguna.
- **Fuente**: §39.
- **En la reescritura**: «Vista de grafo» F6 (diseño de fuerzas fuera del hilo de interfaz).

## B6. Retroenlaces, índice y comentarios (paneles laterales)

- **Qué hace**: tres paneles a la derecha del editor, de izquierda a derecha: Índice, Referencias, Comentarios.
- **Opciones y valores por defecto**: anchos fijos 248, 248 y 280 px (sin redimensionar). «Índice» (H1-H3; vacío «Añade encabezados (H1–H3) para generar el índice.») visible por defecto; «Referencias entrantes» (vacío «Ningún folio enlaza aquí todavía.») oculto; «Comentarios» (campo «Escribe un comentario…», «Resuelto», reabrir, eliminar) oculto. Se alternan con botones de la barra superior; persisten (`workspacePageOutlineVisible` true, `workspaceBacklinksVisible` false, `workspaceCommentsVisible` false).
- **Dónde aparece**: solo escritorio con página abierta (no en kanban/drive/canvas ni zen).
- **Reglas y casos límite**: retroenlaces incluyen bloques `child_page`. Comentarios y ACL por página: «si se confirma que siguen en uso» (plan).
- **Dependencias**: ninguna.
- **Fuente**: no figura en FEATURES.md (salvo ACL/comentarios citados en §44); código `page_outline_panel.dart`, `backlinks_panel.dart`, `comments_panel.dart`.
- **En la reescritura**: esquema, retroenlaces F1/F3 (esqueleto), «Comentarios y ACL de página» F6.
