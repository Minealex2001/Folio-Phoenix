# Quill: lo que dicen las tarjetas de permiso (una línea por cambio).
quillcore-actions-add-blocks = { $count ->
    [one] Engadir 1 bloque a { $page }
   *[other] Engadir { $count } bloques a { $page }
}
quillcore-actions-edit-block = Cambiar un bloque de { $page }
quillcore-actions-remove-blocks = { $count ->
    [one] Quitar 1 bloque de { $page }
   *[other] Quitar { $count } bloques de { $page }
}
quillcore-actions-create-page = Crear a páxina { $page }
quillcore-actions-root = a raíz
quillcore-actions-set-icon = Poñer a icona { $icon } a { $page }
quillcore-actions-remove-icon = Quitar a icona de { $page }
quillcore-actions-create-task = Crear a tarefa { $title } en { $page }
quillcore-actions-update-task = Actualizar unha tarefa de { $page }
quillcore-actions-trash-with-subpages = { $count ->
    [one] Mover { $page } e 1 subpáxina á papeleira
   *[other] Mover { $page } e { $count } subpáxinas á papeleira
}
quillcore-actions-trash = Mover { $page } á papeleira
quillcore-actions-delete-with-subpages = { $count ->
    [one] Borrar para sempre { $page } e 1 subpáxina
   *[other] Borrar para sempre { $page } e { $count } subpáxinas
}
quillcore-actions-empty-trash = { $count ->
    [one] Baleirar a papeleira (1 páxina)
   *[other] Baleirar a papeleira ({ $count } páxinas)
}
quillcore-actions-setting-theme = Tema
quillcore-actions-setting-accent = Acento
quillcore-actions-setting-font = Letra dos títulos
quillcore-actions-appearance = Cambiar a aparencia: { $changes }

quillcore-actions-dest-start = Ao principio
quillcore-actions-dest-end = Ao final
quillcore-actions-dest-after = Despois de { $block }
quillcore-actions-move-start = ao principio de { $page }
quillcore-actions-move-end = ao final de { $page }
quillcore-actions-move-after = despois de { $block } en { $page }
quillcore-actions-move-blocks = { $count ->
    [one] Mover 1 bloque { $place }
   *[other] Mover { $count } bloques { $place }
}
quillcore-actions-convert-block = Converter un bloque de { $page } en { $kind }
quillcore-actions-restore-with-subpages = { $count ->
    [one] Sacar { $page } e 1 subpáxina da papeleira
   *[other] Sacar { $page } e { $count } subpáxinas da papeleira
}
quillcore-actions-restore = Sacar { $page } da papeleira
quillcore-actions-trash-name = Papeleira
quillcore-actions-change-fields = Cambiar { $what } de { $page }
quillcore-actions-restore-version = Devolver { $page } á versión do { $when }
quillcore-actions-untitled-event = (sen título)
quillcore-actions-ev-days = Do { $from } ao { $to } (todo o día)
quillcore-actions-ev-all-day = { $day } (todo o día)
quillcore-actions-ev-same-day = { $day }, de { $from } a { $to }
quillcore-actions-ev-span = Do { $from_day } ás { $from } ao { $to_day } ás { $to }
quillcore-actions-ev-at = { $day }, ás { $time }
quillcore-actions-ev-repeats = Repítese
quillcore-actions-ev-where = Onde: { $value }
quillcore-actions-ev-calendar = Calendario: { $value }
quillcore-actions-ev-absent = Non existe
quillcore-actions-ev-deleted = Eliminado
quillcore-actions-create-event = Crear o evento { $title } en { $calendar }
quillcore-actions-edit-event = Cambiar o evento { $title }{ $scope }
quillcore-actions-delete-event = Eliminar o evento { $title }{ $scope }
quillcore-actions-scope-one = {" "}(só esa vez)
quillcore-actions-scope-following = {" "}(esa vez e as seguintes)
quillcore-actions-field-width = Ancho completo
quillcore-actions-field-tags = Etiquetas
quillcore-actions-field-description = Descrición
quillcore-actions-kind-paragraph = Parágrafo
quillcore-actions-kind-h1 = Título 1
quillcore-actions-kind-h2 = Título 2
quillcore-actions-kind-h3 = Título 3
quillcore-actions-kind-bullet = Lista
quillcore-actions-kind-numbered = Lista numerada
quillcore-actions-kind-todo = Caixa
quillcore-actions-kind-quote = Cita
quillcore-actions-kind-callout = Aviso
quillcore-actions-kind-toggle = Despregable
quillcore-actions-kind-code = Código
quillcore-actions-kind-block = Bloque
quillcore-actions-duplicate-page = Duplicar a páxina { $page }
quillcore-actions-create-folder = Crear o cartafol { $page }
