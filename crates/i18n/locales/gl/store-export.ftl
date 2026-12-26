# Exportar (crates/interop): textos fijos de las exportaciones y avisos.

store-export-note-canvas-shapes = Lenzos en .canvas: as formas e os bloques de Folio van como tarxetas de texto (a páxina conserva o lenzo enteiro)
store-export-note-canvas-strokes = Lenzos en .canvas: os trazos á man non caben en JSON Canvas (a páxina conserva o lenzo enteiro)
store-export-note-missing-attachments = Anexos que faltan na libreta (déixase o enderezo)
store-export-note-big-images = Imaxes de máis de 40 MiB non incrustadas
store-export-note-unreadable-attachments = Anexos que non se puideron ler
store-export-err-page-missing = a páxina non existe ou está na papeleira
store-export-stage-pages = Exportando páxinas
store-export-stage-attachments = Copiando anexos
store-export-kind-task-md = Tarefas: data, prioridade e estado en texto e nun comentario folio
store-export-kind-kanban-md = Taboleiros Kanban: configuración nun comentario folio (as tarxetas son as tarefas)
store-export-kind-meeting-md = Reunións: transcrición lexible + datos completos nun comentario folio
store-export-kind-database-md = Bases de datos: táboa lexible da vista activa + datos completos nun comentario folio
store-export-kind-database-other = Bases de datos: táboa da vista activa (sen filtros; fórmulas e rollups calculados)
store-export-kind-canvas-md = Lenzos: un ficheiro .canvas xunto á páxina (JSON Canvas, ábrese en Obsidian) e datos completos nun comentario folio
store-export-kind-toggle-md = Despregables escritos como listas
store-export-kind-callout-md = Avisos escritos como «> [!NOTE]»
store-export-kind-kanban-other = Taboleiros Kanban amosados como nota (as tarxetas aparecen como tarefas)
store-export-kind-meeting-other = Reunións: resumo e transcrición en texto (sen audio)
store-export-kind-media-pdf = Audio e vídeo: só o nome do ficheiro (copiado en anexos/)
store-export-kind-files-text = Imaxes e ficheiros: só o seu nome
store-export-kind-toc-omitted = Índices e rutas de páxina omitidos
store-export-task-due = vence { $date }
store-export-task-priority = prioridade { $level ->
        [low] baixa
        [medium] media
        [high] alta
        [urgent] urxente
       *[other] { $other }
    }
store-export-task-in-progress = en curso
store-export-task-untitled = Tarefa sen título
store-export-image-link = Imaxe: { $address }
store-export-image-missing = Imaxe non dispoñible: { $address }
store-export-drive-empty = Ficheiros de Drive: baleiro
store-export-drive-title = Ficheiros de Drive
store-export-template-button = botón de modelo
store-export-kanban-note = Taboleiro Kanban: as súas tarxetas son as tarefas desta páxina.
store-export-meeting = Reunión
store-export-meeting-titled = Reunión: { $title }
store-export-database = Base de datos
store-export-kanban-md = Taboleiro Kanban: as tarxetas son as tarefas desta páxina.
store-export-toc = Índice da páxina
store-export-breadcrumb = Ruta da páxina
store-export-block = Bloque «{ $kind }»
store-export-embed-missing = Páxina incrustada que non existe: { $name }
store-export-embed-outside = Páxina incrustada que non está nesta exportación
store-export-column = Columna { $index } de { $total }
store-export-pdf-font = non se puido ler unha fonte
store-export-pdf-failed = non se puido xerar o PDF
store-export-file = Ficheiro: { $name }
store-export-empty = Baleiro
store-export-drive-unreadable = (datos do bloque non lexibles)
store-export-canvas-summary = Lenzo: { $summary }
store-export-canvas-unreadable = Lenzo (non se pode ler)
store-export-template-label = Modelo
store-export-template-text = Texto do modelo…
store-export-no-name = Sen nome

# Follow-up pass
store-export-err-create = non se puido crear { $path }
store-export-notebook-name = Libreta
store-export-err-canvas-svg = SVG do lenzo
store-export-note-pdf-glyphs = PDF: caracteres sen glifo nas fontes (emoji, CJK) omitidos
