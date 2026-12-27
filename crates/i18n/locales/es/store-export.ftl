# Exportar (crates/interop): textos fijos de las exportaciones y avisos.

store-export-note-canvas-shapes = Lienzos en .canvas: las formas y los bloques de Folio van como tarjetas de texto (la página conserva el lienzo entero)
store-export-note-canvas-strokes = Lienzos en .canvas: los trazos a mano no caben en JSON Canvas (la página conserva el lienzo entero)
store-export-note-missing-attachments = Adjuntos que faltan en la libreta (se deja la dirección)
store-export-note-big-images = Imágenes de más de 40 MiB no incrustadas
store-export-note-unreadable-attachments = Adjuntos que no se pudieron leer
store-export-err-page-missing = la página no existe o está en la papelera
store-export-stage-pages = Exportando páginas
store-export-stage-attachments = Copiando adjuntos
store-export-kind-task-md = Tareas: fecha, prioridad y estado en texto y en un comentario folio
store-export-kind-kanban-md = Tableros Kanban: configuración en un comentario folio (las tarjetas son las tareas)
store-export-kind-meeting-md = Reuniones: transcripción legible + datos completos en un comentario folio
store-export-kind-database-md = Bases de datos: tabla legible de la vista activa + datos completos en un comentario folio
store-export-kind-database-other = Bases de datos: tabla de la vista activa (sin filtros; fórmulas y rollups calculados)
store-export-kind-canvas-md = Lienzos: un archivo .canvas junto a la página (JSON Canvas, se abre en Obsidian) y datos completos en un comentario folio
store-export-kind-toggle-md = Desplegables escritos como listas
store-export-kind-callout-md = Avisos escritos como «> [!NOTE]»
store-export-kind-kanban-other = Tableros Kanban mostrados como nota (las tarjetas aparecen como tareas)
store-export-kind-meeting-other = Reuniones: resumen y transcripción en texto (sin audio)
store-export-kind-media-pdf = Audio y vídeo: solo el nombre del archivo (copiado en adjuntos/)
store-export-kind-files-text = Imágenes y archivos: solo su nombre
store-export-kind-toc-omitted = Índices y rutas de página omitidos
store-export-task-due = vence { $date }
store-export-task-priority = prioridad { $level ->
        [low] baja
        [medium] media
        [high] alta
        [urgent] urgente
       *[other] { $other }
    }
store-export-task-in-progress = en curso
store-export-task-untitled = Tarea sin título
store-export-image-link = Imagen: { $address }
store-export-image-missing = Imagen no disponible: { $address }
store-export-drive-empty = Archivos de Drive: vacío
store-export-drive-title = Archivos de Drive
store-export-template-button = botón de plantilla
store-export-kanban-note = Tablero Kanban: sus tarjetas son las tareas de esta página.
store-export-meeting = Reunión
store-export-meeting-titled = Reunión: { $title }
store-export-database = Base de datos
store-export-kanban-md = Tablero Kanban: las tarjetas son las tareas de esta página.
store-export-toc = Índice de la página
store-export-breadcrumb = Ruta de la página
store-export-block = Bloque «{ $kind }»
store-export-embed-missing = Página incrustada que no existe: { $name }
store-export-embed-outside = Página incrustada que no está en esta exportación
store-export-column = Columna { $index } de { $total }
store-export-pdf-font = no se pudo leer una fuente
store-export-pdf-failed = no se pudo generar el PDF
store-export-file = Archivo: { $name }
store-export-empty = Vacío
store-export-drive-unreadable = (datos del bloque no legibles)
store-export-canvas-summary = Lienzo: { $summary }
store-export-canvas-unreadable = Lienzo (no se puede leer)
store-export-template-label = Plantilla
store-export-template-text = Texto de la plantilla…
store-export-no-name = Sin nombre

# Follow-up pass
store-export-err-create = no se pudo crear { $path }
store-export-notebook-name = Libreta
store-export-err-canvas-svg = SVG del lienzo
store-export-note-pdf-glyphs = PDF: caracteres sin glifo en las fuentes (emoji, CJK) omitidos
