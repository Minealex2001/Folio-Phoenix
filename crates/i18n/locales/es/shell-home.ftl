shell-home-tasks = { $count ->
        [one] { $count } tarea
       *[other] { $count } tareas
    }
shell-home-events = { $count ->
        [one] { $count } evento
       *[other] { $count } eventos
    }
shell-home-more-tasks = { $count ->
        [one] más de { $count } tarea
       *[other] más de { $count } tareas
    }
shell-home-more-events = { $count ->
        [one] más de { $count } evento
       *[other] más de { $count } eventos
    }
shell-home-all-done = Todas las tareas de hoy, hechas.
shell-home-nothing-left = No te queda nada para hoy.
shell-home-nothing-today = No tienes nada para hoy.
shell-home-lead-fresh = Hoy tienes
shell-home-lead-one-left = Hoy te queda
shell-home-lead-more-left = Hoy te quedan
shell-home-and = y
shell-home-all-done-one-left = Todas las tareas de hoy, hechas. Te queda
shell-home-all-done-more-left = Todas las tareas de hoy, hechas. Te quedan
shell-home-image-open-failed = No se pudo abrir tu imagen de Inicio; vuelve a estar el paisaje.
shell-home-image-use = Usar en Inicio
shell-home-image-no-folder = Folio no tiene dónde guardar la imagen.
shell-home-image-cannot-open = Folio no puede abrir esa imagen. Prueba con otra: PNG, JPG, WebP, GIF o BMP, de hasta 64 MB.
shell-home-frame-hint = Arrastra la imagen arriba o abajo
shell-home-customise = Personalizar
shell-home-image-stored = Folio guarda una copia en este equipo, sin cifrar y fuera de tus libretas.
shell-home-image-copying = Copiando la imagen…
shell-home-image-change = Cambiar…
shell-home-image-own = Usar una imagen tuya…
shell-home-frame = Encuadrar
shell-home-back-to-landscape = Volver al paisaje
shell-home-your-image = Tu imagen
shell-home-nothing-to-frame = Es tan ancha que ya se ve toda su altura: no hay nada que encuadrar.
shell-home-scene = Escena
shell-home-color = Color
shell-home-motion-still = Quieto: «Reducir movimiento» está puesto en Ajustes.
shell-home-motion-image = La imagen sigue un poco al ratón.
shell-home-motion-landscape = El paisaje se mueve despacio y sigue un poco al ratón.
shell-home-motion = Movimiento
shell-home-new-event-placeholder = Nuevo evento… prueba «cena mañana 21:00»
shell-home-new-task-placeholder = Nueva tarea… prueba «mañana», p1, #etiqueta
shell-home-task-note = Tarea
shell-home-all-day = Todo el día
shell-home-until = Hasta las { $time }
shell-home-join = Unirse
shell-home-join-to = Unirse a { $name }
shell-home-prio-highest = Prioridad muy alta
shell-home-prio-high = Prioridad alta
shell-home-prio-medium = Prioridad media
shell-home-prio-low = Prioridad baja
shell-home-prio-lowest = Prioridad muy baja
shell-home-task-hint = Enter la añade a «{ $inbox }» · Esc cierra · { $shortcut } abre Tareas
shell-home-event-hint = Enter lo crea en tu primer calendario (con hora, o de todo el día) · Esc cierra
shell-home-add-task = Añadir tarea
shell-home-open-calendar = Abrir el calendario
shell-home-loading = Cargando tu día…
shell-home-create-event = Crear un evento
shell-home-nothing-today-block = No hay tareas ni eventos para hoy.
shell-home-open-tasks = Tareas pendientes
shell-home-view-open-tasks = { $count ->
        [one] Ver la tarea pendiente
       *[other] Ver las { $count } tareas pendientes
    }
shell-home-next-days = Próximos días
shell-home-notes-of = Notas del { $date }
shell-home-keep-writing = Seguir escribiendo
shell-home-view-recent = Ver recientes
shell-home-no-notes-that-day = No se editó ninguna nota ese día.
shell-home-no-notes-yet = Aún no has editado ninguna nota.
shell-home-legend-events = Eventos
shell-home-legend-notes = Notas editadas
shell-home-capture-note = Nota
shell-home-capture-event = Evento
shell-home-quick-capture = Captura rápida
shell-home-empty-title = Tu libreta está vacía
shell-home-empty-detail = Crea tu primera nota o añade una tarea con la captura rápida.
shell-home-create-note = Crear una nota
shell-home-part-calendar = Calendario
shell-home-part-favorites = Favoritas
shell-home-part-roots = Páginas principales
shell-home-part-search = Buscar
shell-home-part-clock = Reloj
shell-home-part-notebook = Estado de la libreta
shell-home-part-news = Novedades de la versión
shell-home-part-tip = Consejo del día
shell-home-part-up = Subir
shell-home-part-to-main = Pasar a la columna principal
shell-home-part-to-side = Pasar a la columna lateral
shell-home-part-remove = Quitar
shell-home-arrange = Personalizar Inicio
shell-home-arrange-reset = Como venía
shell-home-arrange-add = Añadir
shell-home-arrange-all = Ya están todos.
shell-home-favorites-none = Añádelas desde el menú de cada página.
shell-home-search-notebook = Buscar en la libreta
shell-home-notebook-pages = { $count ->
    [one] { $count } página
   *[other] { $count } páginas
}
shell-home-notebook-tasks = { $count ->
    [one] { $count } tarea abierta
   *[other] { $count } tareas abiertas
}
shell-home-notebook-locked = Con contraseña
shell-home-notebook-plain = Sin contraseña
shell-home-notebook-cloud = En Folio Cloud
shell-home-notebook-backup = Última copia: { $when }
shell-home-news-title = Novedades de Folio { $version }
shell-home-news-1 = Plantillas y bloques sincronizados.
shell-home-news-2 = Los PDF, los vídeos y el audio se ven dentro de la página.
shell-home-news-3 = Más colores de acento, el tuyo y un tema OLED.
shell-home-news-4 = Inicio a tu gusto.
shell-home-news-all = Todas las novedades
shell-home-tip-1 = Escribe «/» en una línea vacía para ver todos los bloques.
shell-home-tip-2 = Escribe «@» para enlazar otra página.
shell-home-tip-3 = [search] busca desde cualquier pantalla.
shell-home-tip-4 = «Llamar a Ana mañana a las 10» crea la tarea con su fecha y su hora.
shell-home-tip-5 = Arrastra una página del árbol al texto y se queda como enlace.
shell-home-tip-6 = Abre Quill con [quill] y pregúntale por algo de tu libreta.
shell-home-tip-7 = Cualquier página se puede guardar como plantilla desde su menú.
shell-home-tip-8 = Un bloque sincronizado se cambia a la vez en todas sus páginas.
shell-home-tip-9 = El historial de cada página está en el panel derecho.
shell-home-tip-10 = Selecciona texto para ver la barra de formato.
shell-home-tip-11 = [zen] deja solo el texto en pantalla.
shell-home-tip-12 = Los atajos se cambian en Ajustes › Atajos.
shell-home-part-shortcuts = Accesos
shell-home-part-music = Música
shell-home-part-repeats = Se repite
shell-home-part-bookmarks = Marcadores
shell-home-part-databases = Bases de datos
shell-home-part-activity = Actividad
shell-home-go-graph = Grafo
shell-home-go-templates = Plantillas
shell-home-go-folder = Carpeta
shell-home-go-import = Importar
shell-home-go-sync = Sincronizar
shell-home-go-lock = Bloquear
shell-home-go-settings = Ajustes
shell-home-quill-tasks = ¿Por qué tarea empiezo?
shell-home-quill-week = Resume mi semana
shell-home-quill-notes = ¿Qué dejé a medias?
shell-home-quill-open = Otra pregunta
shell-home-music-open = Elegir música
shell-home-music-connect = Conectar Spotify
shell-home-cloud-why = Tus libretas en todos tus equipos, cifradas.
shell-home-cloud-in = Entrar
shell-home-cloud-here = Esta libreta solo está aquí
shell-home-cloud-conflict = Dos cambios a la vez
shell-home-cloud-open = Cuenta
shell-home-repeats-none = Ninguna tarea se repite.
shell-home-bookmarks-none = Aún no hay marcadores.
shell-home-databases-none = Aún no hay bases de datos.
shell-home-activity-none = Aún no ha pasado nada.
shell-home-did-edit = Editada
shell-home-did-create = Creada
shell-home-did-trash = A la papelera
shell-home-did-task = Tarea hecha
shell-home-columns = Columnas
shell-home-columns-auto = Automático
shell-home-columns-one = Una
shell-home-columns-two = Dos
shell-home-clock-twelve = 12 horas
shell-home-clock-seconds = Segundos
shell-home-clock-zone = Zona horaria
shell-home-clock-am = a. m.
shell-home-clock-pm = p. m.
shell-home-database-rows = { $count ->
        [one] { $count } fila
       *[other] { $count } filas
    }
shell-home-part-links = Conexiones
shell-home-part-weather = El tiempo
shell-home-links-connect = Conectar Jira, GitHub…
shell-home-notebook-folders = { $count ->
    [one] { $count } carpeta
   *[other] { $count } carpetas
}
shell-home-notebook-done = { $count ->
    [one] { $count } tarea hecha
   *[other] { $count } tareas hechas
}
