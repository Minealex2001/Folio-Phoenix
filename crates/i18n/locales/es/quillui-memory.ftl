# Quill: interfaz.

quillui-memory-f-all = Todo
quillui-memory-f-chat = Chats
quillui-memory-f-page = Notas
quillui-memory-f-meeting = Reuniones
quillui-memory-f-import = Importados
quillui-memory-f-manual = A mano
quillui-memory-f-pinned = Fijados
quillui-memory-o-chat = De un chat
quillui-memory-o-page-named = De “{ $label }”
quillui-memory-o-page = De una nota
quillui-memory-o-meeting = De una reunión
quillui-memory-o-import-named = Importado de { $label }
quillui-memory-o-import = Importado de otra IA
quillui-memory-o-manual = Añadido a mano
quillui-memory-fake-provider = el proveedor de prueba
quillui-memory-learnt-extracted = Extraído con { $name }
quillui-memory-learnt = Aprendido con { $name }
quillui-memory-day-today = hoy
quillui-memory-day-yesterday = ayer
quillui-memory-g-pinned = Fijados
quillui-memory-g-recent = Recientes
quillui-memory-g-older = Anteriores
quillui-memory-err-no-notebook = no hay ninguna libreta abierta
quillui-memory-err-timeout = la libreta no respondió a tiempo
quillui-memory-fail-edit = No se pudo corregir el recuerdo.
quillui-memory-fail-pin = No se pudo fijar el recuerdo.
quillui-memory-fail-delete = No se pudo borrar el recuerdo.
quillui-memory-fail-restore = No se pudo recuperar el recuerdo.
quillui-memory-fail-add = No se pudo añadir el recuerdo.
quillui-memory-fail-other = No se pudo hacer el cambio.
quillui-memory-learnt-bar = { $count ->
        [one] Quill aprendió 1 cosa nueva { $from }. Están marcadas como nuevas.
       *[other] Quill aprendió { $count } cosas nuevas { $from }. Están marcadas como nuevas.
    }
quillui-memory-from-chat = de un chat
quillui-memory-from-page-named = de “{ $label }”
quillui-memory-from-page = de una nota
quillui-memory-from-meeting = de una reunión
quillui-memory-toast-edited = Recuerdo corregido. Quill usa ya la versión nueva.
quillui-memory-toast-pinned = Fijado: Quill lo tendrá siempre presente.
quillui-memory-toast-unpinned = Ya no está fijado.
quillui-memory-toast-added = Recuerdo añadido. Quill ya lo tiene en cuenta.
quillui-memory-toast-no-chat = Esa conversación ya no existe.
quillui-memory-toast-no-meeting = Esa reunión ya no está en la libreta.
quillui-memory-toast-learning-on = Quill aprende de { $what }.
quillui-memory-toast-learning-off = Quill deja de aprender de { $what }. Lo que ya sabe se queda.
quillui-memory-what-chats = los chats
quillui-memory-what-pages = las notas
quillui-memory-what-meetings = las reuniones
quillui-memory-crumb = Memoria
quillui-memory-title = Memoria de Quill
quillui-memory-intro = Lo que Quill sabe de ti y de «{ $name }». Lo aprende solo de tus chats, tus notas y tus reuniones. Aquí lo ves, lo corriges o lo borras; si un recuerdo está mal, Quill deja de usarlo en cuanto lo cambias.
quillui-memory-empty-filter = No hay recuerdos en «{ $filter }».
quillui-memory-empty-search = Nada en la memoria coincide con «{ $query }».
quillui-memory-empty-search-filter = Nada en la memoria coincide con «{ $query }» con este filtro.
quillui-memory-count = { $count ->
        [0] Memoria vacía
        [one] 1 recuerdo
       *[other] { $count } recuerdos
    }
quillui-memory-learning = Quill está aprendiendo…
quillui-memory-paused-busy = Aprender está en pausa: el equipo está ocupado con otro programa.
quillui-memory-results = { $count ->
        [one] 1 resultado
       *[other] { $count } resultados
    }
quillui-memory-add-title = Añadir un recuerdo
quillui-memory-add-hint = Intro guarda · Esc cancela. Un hecho por recuerdo, que se entienda solo.
quillui-memory-edit-hint = Intro guarda · Esc cancela
quillui-memory-open-chat = Abrir el chat «{ $label }»
quillui-memory-open-meeting = Abrir la reunión «{ $label }»
quillui-memory-open-origin = Abrir el origen
quillui-memory-edited-by-you = corregido por ti
quillui-memory-new = Nuevo
quillui-memory-unpin = Dejar de fijar
quillui-memory-pin = Fijar: Quill lo tiene siempre presente
quillui-memory-correct = Corregir
quillui-memory-ph-search = Buscar en la memoria…
quillui-memory-ph-add = Algo que Quill deba saber de ti…
quillui-memory-ph-edit = El recuerdo corregido
quillui-memory-close-notice = Cerrar el aviso
quillui-memory-show-more = Mostrar más ({ $rest })
quillui-memory-clear-search = Borrar la búsqueda
quillui-memory-add-btn-tip = Añadir un recuerdo a mano
quillui-memory-empty-chat = Hablar con Quill
quillui-memory-empty-add = Añadir uno a mano
quillui-memory-empty-import = Importar de otra IA
quillui-memory-empty-title = Quill aún no recuerda nada de esta libreta
quillui-memory-empty-desc = Irá aprendiendo solo de tus chats, tus notas y tus reuniones: quién lleva qué, qué se decidió, cómo te gusta trabajar. Todo aparecerá aquí con su origen, para que lo corrijas o lo borres.
quillui-memory-card-learns = Aprende de
quillui-memory-card-learns-desc = Apaga una fuente y Quill deja de aprender de ella. Lo que ya sabe se queda hasta que lo borres.
quillui-memory-learns-off = Quill está apagado o sin modelo: no aprende nada hasta que lo configures.
quillui-memory-learns-no-model = No aprende: falta un modelo. Puede ser de este equipo o de la nube.
quillui-memory-learns-needs-far = Aprende con un modelo de la nube o con tu clave.
quillui-memory-learn-with = Aprender con { $name }
quillui-memory-learn-trouble = No puede aprender ahora: { $error } Lo intentará más tarde.
quillui-memory-card-import = Importar de otra IA
quillui-memory-card-import-desc = Trae lo que ChatGPT, Claude o Gemini recuerdan de ti. Ves la lista antes de guardar nada.
quillui-memory-card-stored = Dónde se guarda
quillui-memory-card-stored-desc = Dentro de «{ $name }», cifrada con ella. Otra libreta tiene su propia memoria y Quill no mezcla las dos. Viaja con las copias de seguridad.
quillui-memory-card-uses = Cómo la usa
quillui-memory-card-uses-desc = Quill busca en la memoria igual que en tus páginas y la cita cuando la usa. Los recuerdos fijados los tiene siempre presentes. En un chat temporal no la usa ni la amplía.
quillui-memory-settings-btn = Ajustes de la memoria
quillui-memory-src-off-cloud = apagado: saldría a { $provider }
quillui-memory-warn = Para aprender de { $what }, Quill enviará su texto a { $provider }. Sale del equipo y lo trata ese proveedor. Con un modelo en este equipo no sale nada.
quillui-memory-warn-send = Enviar a { $provider }
quillui-memory-deleted = Recuerdo borrado. Quill ya no lo usa.
quillui-memory-options = Opciones de la memoria
quillui-memory-reach = Cómo escribo a cada persona
quillui-memory-reach-desc = Se guarda la primera vez que eliges
quillui-memory-reach-forget = Olvidar
