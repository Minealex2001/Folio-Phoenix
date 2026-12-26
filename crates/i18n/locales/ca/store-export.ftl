# Exportar (crates/interop): textos fijos de las exportaciones y avisos.

store-export-note-canvas-shapes = Llenços en .canvas: les formes i els blocs de Folio van com a targetes de text (la pàgina conserva el llenç sencer)
store-export-note-canvas-strokes = Llenços en .canvas: els traços a mà no caben a JSON Canvas (la pàgina conserva el llenç sencer)
store-export-note-missing-attachments = Adjunts que falten a la llibreta (es deixa l'adreça)
store-export-note-big-images = Imatges de més de 40 MiB no incrustades
store-export-note-unreadable-attachments = Adjunts que no s'han pogut llegir
store-export-err-page-missing = la pàgina no existeix o és a la paperera
store-export-stage-pages = Exportant pàgines
store-export-stage-attachments = Copiant adjunts
store-export-kind-task-md = Tasques: data, prioritat i estat en text i en un comentari folio
store-export-kind-kanban-md = Taulers Kanban: configuració en un comentari folio (les targetes són les tasques)
store-export-kind-meeting-md = Reunions: transcripció llegible + dades completes en un comentari folio
store-export-kind-database-md = Bases de dades: taula llegible de la vista activa + dades completes en un comentari folio
store-export-kind-database-other = Bases de dades: taula de la vista activa (sense filtres; fórmules i rollups calculats)
store-export-kind-canvas-md = Llenços: un fitxer .canvas al costat de la pàgina (JSON Canvas, s'obre a Obsidian) i dades completes en un comentari folio
store-export-kind-toggle-md = Desplegables escrits com a llistes
store-export-kind-callout-md = Avisos escrits com «> [!NOTE]»
store-export-kind-kanban-other = Taulers Kanban mostrats com a nota (les targetes apareixen com a tasques)
store-export-kind-meeting-other = Reunions: resum i transcripció en text (sense àudio)
store-export-kind-media-pdf = Àudio i vídeo: només el nom del fitxer (copiat a adjunts/)
store-export-kind-files-text = Imatges i fitxers: només el nom
store-export-kind-toc-omitted = Índexs i rutes de pàgina omesos
store-export-task-due = venç { $date }
store-export-task-priority = prioritat { $level ->
        [low] baixa
        [medium] mitjana
        [high] alta
        [urgent] urgent
       *[other] { $other }
    }
store-export-task-in-progress = en curs
store-export-task-untitled = Tasca sense títol
store-export-image-link = Imatge: { $address }
store-export-image-missing = Imatge no disponible: { $address }
store-export-drive-empty = Fitxers de Drive: buit
store-export-drive-title = Fitxers de Drive
store-export-template-button = botó de plantilla
store-export-kanban-note = Tauler Kanban: les targetes són les tasques d'aquesta pàgina.
store-export-meeting = Reunió
store-export-meeting-titled = Reunió: { $title }
store-export-database = Base de dades
store-export-kanban-md = Tauler Kanban: les targetes són les tasques d'aquesta pàgina.
store-export-toc = Índex de la pàgina
store-export-breadcrumb = Ruta de la pàgina
store-export-block = Bloc «{ $kind }»
store-export-embed-missing = Pàgina incrustada que no existeix: { $name }
store-export-embed-outside = Pàgina incrustada que no és en aquesta exportació
store-export-column = Columna { $index } de { $total }
store-export-pdf-font = no s'ha pogut llegir una font
store-export-pdf-failed = no s'ha pogut generar el PDF
store-export-file = Fitxer: { $name }
store-export-empty = Buit
store-export-drive-unreadable = (dades del bloc no llegibles)
store-export-canvas-summary = Llenç: { $summary }
store-export-canvas-unreadable = Llenç (no es pot llegir)
store-export-template-label = Plantilla
store-export-template-text = Text de la plantilla…
store-export-no-name = Sense nom

# Follow-up pass
store-export-err-create = no s'ha pogut crear { $path }
store-export-notebook-name = Llibreta
store-export-err-canvas-svg = SVG del llenç
store-export-note-pdf-glyphs = PDF: s'han omès caràcters sense glif a les fonts (emoji, CJK)
