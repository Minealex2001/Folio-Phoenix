# Quill: lo que dicen las tarjetas de permiso (una línea por cambio).
quillcore-actions-add-blocks = { $count ->
    [one] Añadir 1 bloque a { $page }
   *[other] Añadir { $count } bloques a { $page }
}
quillcore-actions-edit-block = Cambiar un bloque de { $page }
quillcore-actions-remove-blocks = { $count ->
    [one] Quitar 1 bloque de { $page }
   *[other] Quitar { $count } bloques de { $page }
}
quillcore-actions-create-page = Crear la página { $page }
quillcore-actions-root = la raíz
quillcore-actions-set-icon = Poner el icono { $icon } a { $page }
quillcore-actions-remove-icon = Quitar el icono de { $page }
quillcore-actions-create-task = Crear la tarea { $title } en { $page }
quillcore-actions-update-task = Actualizar una tarea de { $page }
quillcore-actions-trash-with-subpages = { $count ->
    [one] Mover { $page } y 1 subpágina a la papelera
   *[other] Mover { $page } y { $count } subpáginas a la papelera
}
quillcore-actions-trash = Mover { $page } a la papelera
quillcore-actions-delete-with-subpages = { $count ->
    [one] Borrar para siempre { $page } y 1 subpágina
   *[other] Borrar para siempre { $page } y { $count } subpáginas
}
quillcore-actions-empty-trash = { $count ->
    [one] Vaciar la papelera (1 página)
   *[other] Vaciar la papelera ({ $count } páginas)
}
quillcore-actions-setting-theme = Tema
quillcore-actions-setting-accent = Acento
quillcore-actions-setting-font = Letra de los títulos
quillcore-actions-appearance = Cambiar la apariencia: { $changes }

quillcore-actions-dest-start = Al principio
quillcore-actions-dest-end = Al final
quillcore-actions-dest-after = Tras { $block }
quillcore-actions-move-start = al principio de { $page }
quillcore-actions-move-end = al final de { $page }
quillcore-actions-move-after = tras { $block } en { $page }
quillcore-actions-move-blocks = { $count ->
    [one] Mover 1 bloque { $place }
   *[other] Mover { $count } bloques { $place }
}
quillcore-actions-convert-block = Convertir un bloque de { $page } en { $kind }
quillcore-actions-restore-with-subpages = { $count ->
    [one] Sacar { $page } y 1 subpágina de la papelera
   *[other] Sacar { $page } y { $count } subpáginas de la papelera
}
quillcore-actions-restore = Sacar { $page } de la papelera
quillcore-actions-trash-name = Papelera
quillcore-actions-change-fields = Cambiar { $what } de { $page }
quillcore-actions-restore-version = Devolver { $page } a la versión del { $when }
quillcore-actions-untitled-event = (sin título)
quillcore-actions-ev-days = Del { $from } al { $to } (todo el día)
quillcore-actions-ev-all-day = { $day } (todo el día)
quillcore-actions-ev-same-day = { $day }, de { $from } a { $to }
quillcore-actions-ev-span = Del { $from_day } a las { $from } al { $to_day } a las { $to }
quillcore-actions-ev-at = { $day }, a las { $time }
quillcore-actions-ev-repeats = Se repite
quillcore-actions-ev-where = Dónde: { $value }
quillcore-actions-ev-calendar = Calendario: { $value }
quillcore-actions-ev-absent = No existe
quillcore-actions-ev-deleted = Borrado
quillcore-actions-create-event = Crear el evento { $title } en { $calendar }
quillcore-actions-edit-event = Cambiar el evento { $title }{ $scope }
quillcore-actions-delete-event = Borrar el evento { $title }{ $scope }
quillcore-actions-scope-one = {" "}(solo esa vez)
quillcore-actions-scope-following = {" "}(esa vez y las siguientes)
quillcore-actions-field-width = Ancho completo
quillcore-actions-field-tags = Etiquetas
quillcore-actions-field-description = Descripción
quillcore-actions-kind-paragraph = Párrafo
quillcore-actions-kind-h1 = Título 1
quillcore-actions-kind-h2 = Título 2
quillcore-actions-kind-h3 = Título 3
quillcore-actions-kind-bullet = Lista
quillcore-actions-kind-numbered = Lista numerada
quillcore-actions-kind-todo = Casilla
quillcore-actions-kind-quote = Cita
quillcore-actions-kind-callout = Aviso
quillcore-actions-kind-toggle = Desplegable
quillcore-actions-kind-code = Código
quillcore-actions-kind-block = Bloque
quillcore-actions-duplicate-page = Duplicar la página { $page }
quillcore-actions-create-folder = Crear la carpeta { $page }
