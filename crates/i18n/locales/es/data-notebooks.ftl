# Libretas: papelera, mover, mantenimiento, asociación de archivos.

data-notebooks-assoc-type = Copia de seguridad de { $app }
data-notebooks-assoc-comment = Notas, tareas, calendario y reuniones
data-notebooks-maint-snapshot = No se pudo guardar una versión
data-notebooks-maint-prune = No se pudieron podar las versiones antiguas
data-notebooks-maint-trash = No se pudo vaciar la papelera antigua
data-notebooks-maint-gc = No se pudieron liberar los archivos sin usar
data-notebooks-move-search = Buscar una página o carpeta
data-notebooks-move-root = Raíz de la libreta
data-notebooks-move-current = Ubicación actual
data-notebooks-move-none = Ninguna página ni carpeta se llama así.
data-notebooks-move-here = Mover aquí
data-notebooks-move-title = Mover «{ $title }»
data-notebooks-move-sub = Elige dónde ponerla: irá al final de esa página o carpeta.
data-notebooks-trash-never = no caduca
data-notebooks-trash-restored-in = «{ $title }» restaurada en «{ $parent }»
data-notebooks-trash-search = Buscar en la papelera
data-notebooks-trash-restore-failed = No se pudo restaurar: { $error }
data-notebooks-trash-restore-timeout = No se pudo restaurar: tiempo agotado
data-notebooks-trash-deleted = «{ $title }» se eliminó para siempre
data-notebooks-trash-delete-failed = No se pudo eliminar: { $error }
data-notebooks-trash-delete-timeout = No se pudo eliminar: tiempo agotado
data-notebooks-trash-empty-failed = No se pudo vaciar la papelera: { $error }
data-notebooks-trash-empty-timeout = No se pudo vaciar la papelera: tiempo agotado
data-notebooks-trash-moved = Movida el { $when }
data-notebooks-trash-returns-to = volverá a «{ $parent }»
data-notebooks-trash-restore = Restaurar
data-notebooks-trash-delete-forever = Eliminar para siempre
data-notebooks-trash-title = Papelera
data-notebooks-trash-detail = Las páginas se borran solas a los { $days } días. Mientras tanto puedes restaurarlas con sus subpáginas.
data-notebooks-trash-empty = Vaciar papelera
data-notebooks-trash-read-failed = No se pudo leer la papelera: { $error }
data-notebooks-trash-is-empty = La papelera está vacía
data-notebooks-trash-no-match = Ninguna página coincide con la búsqueda
data-notebooks-trash-confirm-title = ¿Eliminar para siempre?
data-notebooks-trash-confirm-empty-title = ¿Vaciar la papelera?
data-notebooks-trash-today = se borra hoy
data-notebooks-trash-tomorrow = se borra mañana
data-notebooks-trash-restored-root-gone = «{ $title }» restaurada en el nivel raíz (su página madre ya no existe)
data-notebooks-trash-restored-root = «{ $title }» restaurada en el nivel raíz
data-notebooks-trash-returns-root = volverá al nivel raíz
data-notebooks-trash-root = nivel raíz
data-notebooks-trash-confirm-one = «{ $title }» y sus subpáginas se eliminarán definitivamente, con todas sus versiones. Esta acción no se puede deshacer.
data-notebooks-trash-in-days = { $count ->
        [one] se borra en { $count } día
       *[other] se borra en { $count } días
    }
data-notebooks-trash-subpages = { $count ->
        [one] { $count } subpágina
       *[other] { $count } subpáginas
    }
data-notebooks-trash-emptied = { $count ->
        [one] Papelera vaciada ({ $count } página eliminada)
       *[other] Papelera vaciada ({ $count } páginas eliminadas)
    }
data-notebooks-trash-confirm-empty = { $count ->
        [one] Se eliminarán definitivamente { $count } página de la papelera, con sus versiones. Esta acción no se puede deshacer.
       *[other] Se eliminarán definitivamente { $count } páginas de la papelera, con sus versiones. Esta acción no se puede deshacer.
    }

data-notebooks-synced-name = Libreta sincronizada
