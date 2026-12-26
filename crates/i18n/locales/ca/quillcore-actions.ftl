# Quill: lo que dicen las tarjetas de permiso (una línea por cambio).
quillcore-actions-add-blocks = { $count ->
    [one] Afegir 1 bloc a { $page }
   *[other] Afegir { $count } blocs a { $page }
}
quillcore-actions-edit-block = Canviar un bloc de { $page }
quillcore-actions-remove-blocks = { $count ->
    [one] Treure 1 bloc de { $page }
   *[other] Treure { $count } blocs de { $page }
}
quillcore-actions-create-page = Crear la pàgina { $page }
quillcore-actions-root = l'arrel
quillcore-actions-set-icon = Posar la icona { $icon } a { $page }
quillcore-actions-remove-icon = Treure la icona de { $page }
quillcore-actions-create-task = Crear la tasca { $title } a { $page }
quillcore-actions-update-task = Actualitzar una tasca de { $page }
quillcore-actions-trash-with-subpages = { $count ->
    [one] Moure { $page } i 1 subpàgina a la paperera
   *[other] Moure { $page } i { $count } subpàgines a la paperera
}
quillcore-actions-trash = Moure { $page } a la paperera
quillcore-actions-delete-with-subpages = { $count ->
    [one] Esborrar per sempre { $page } i 1 subpàgina
   *[other] Esborrar per sempre { $page } i { $count } subpàgines
}
quillcore-actions-empty-trash = { $count ->
    [one] Buidar la paperera (1 pàgina)
   *[other] Buidar la paperera ({ $count } pàgines)
}
quillcore-actions-setting-theme = Tema
quillcore-actions-setting-accent = Accent
quillcore-actions-setting-font = Lletra dels títols
quillcore-actions-appearance = Canviar l'aparença: { $changes }

quillcore-actions-dest-start = Al principi
quillcore-actions-dest-end = Al final
quillcore-actions-dest-after = Després de { $block }
quillcore-actions-move-start = al principi de { $page }
quillcore-actions-move-end = al final de { $page }
quillcore-actions-move-after = després de { $block } a { $page }
quillcore-actions-move-blocks = { $count ->
    [one] Moure 1 bloc { $place }
   *[other] Moure { $count } blocs { $place }
}
quillcore-actions-convert-block = Convertir un bloc de { $page } en { $kind }
quillcore-actions-restore-with-subpages = { $count ->
    [one] Treure { $page } i 1 subpàgina de la paperera
   *[other] Treure { $page } i { $count } subpàgines de la paperera
}
quillcore-actions-restore = Treure { $page } de la paperera
quillcore-actions-trash-name = Paperera
quillcore-actions-change-fields = Canviar { $what } de { $page }
quillcore-actions-restore-version = Tornar { $page } a la versió del { $when }
quillcore-actions-untitled-event = (sense títol)
quillcore-actions-ev-days = Del { $from } al { $to } (tot el dia)
quillcore-actions-ev-all-day = { $day } (tot el dia)
quillcore-actions-ev-same-day = { $day }, de { $from } a { $to }
quillcore-actions-ev-span = Del { $from_day } a les { $from } al { $to_day } a les { $to }
quillcore-actions-ev-at = { $day }, a les { $time }
quillcore-actions-ev-repeats = Es repeteix
quillcore-actions-ev-where = On: { $value }
quillcore-actions-ev-calendar = Calendari: { $value }
quillcore-actions-ev-absent = No existeix
quillcore-actions-ev-deleted = Esborrat
quillcore-actions-create-event = Crear l'esdeveniment { $title } a { $calendar }
quillcore-actions-edit-event = Canviar l'esdeveniment { $title }{ $scope }
quillcore-actions-delete-event = Esborrar l'esdeveniment { $title }{ $scope }
quillcore-actions-scope-one = {" "}(només aquesta vegada)
quillcore-actions-scope-following = {" "}(aquesta vegada i les següents)
quillcore-actions-field-width = Amplada completa
quillcore-actions-field-tags = Etiquetes
quillcore-actions-field-description = Descripció
quillcore-actions-kind-paragraph = Paràgraf
quillcore-actions-kind-h1 = Títol 1
quillcore-actions-kind-h2 = Títol 2
quillcore-actions-kind-h3 = Títol 3
quillcore-actions-kind-bullet = Llista
quillcore-actions-kind-numbered = Llista numerada
quillcore-actions-kind-todo = Casella
quillcore-actions-kind-quote = Cita
quillcore-actions-kind-callout = Avís
quillcore-actions-kind-toggle = Desplegable
quillcore-actions-kind-code = Codi
quillcore-actions-kind-block = Bloc
quillcore-actions-duplicate-page = Duplicar la pàgina { $page }
quillcore-actions-create-folder = Crear la carpeta { $page }
