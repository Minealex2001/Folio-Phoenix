# Tareas de otros servicios y avisos a un canal (crates/connect)
connect-err-address = Esa dirección no vale.
connect-err-key = La clave no vale o no tiene permiso.
connect-err-gone = No está, o esta clave no puede verlo.
connect-err-busy = Demasiadas peticiones. Folio lo intenta otra vez más tarde.
connect-err-no-way = Allí no se puede pasar a ese estado desde el que tiene.
connect-err-refused = No lo ha aceptado (error { $status }).
connect-err-refused-why = No lo ha aceptado: { $why }
connect-err-network = No contesta. Comprueba la conexión y la dirección.
connect-err-odd = Ha contestado algo que Folio no entiende.
connect-state-open = Abierta
connect-state-closed = Cerrada

connect-err-here = No se ha podido guardar en la libreta.
connect-no-key = Falta la clave de { $name } en este equipo. Ponla en Integraciones.
connect-synced =
    { $came ->
        [0] Al día
        [one] Ha llegado 1 tarea
       *[other] Han llegado { $came } tareas
    }{ $changed ->
        [0] { "" }
        [one] { " " }· 1 cambio
       *[other] { " " }· { $changed } cambios
    }
connect-retry = Reintentar
connect-done = Listo
connect-remove = Quitar

# Avisos: lo que llega al canal
connect-say-hello = Folio avisará aquí de lo que elijas.
connect-say-test = Prueba de Folio.
connect-say-due = Vence: { $title } ({ $page })
connect-say-new = Tarea nueva: { $title } ({ $page })
connect-say-done = Hecha: { $title } ({ $page })
connect-say-due-many = Vencen { $n } tareas.
connect-say-new-many = { $n } tareas nuevas.
connect-say-done-many = { $n } tareas hechas.
connect-say-copy-failed = Ha fallado una copia de seguridad.
connect-say-sync-failed = La sincronización se ha detenido.

# Tablero
connect-menu = Traer tareas de…
connect-menu-linked = Tareas de { $name }…
connect-pill-bad = con problemas
connect-pill-tip = Sincronizar con { $name }
connect-ago-now = ahora
connect-ago-min = hace { $n } min
connect-ago-hours = hace { $n } h
connect-card-pull = { $key } · pull request
connect-clash = En conflicto
connect-clash-here = Aquí: { $text }
connect-clash-there = En { $name }: { $text }
connect-clash-keep-here = Aquí
connect-clash-text = este texto
connect-clash-other-text = otro texto

# Panel «Traer tareas de…»
connect-panel-title = Traer tareas de { $name }
connect-panel-title-none = Traer tareas
connect-panel-not-yours = Lo sincroniza otra persona.
connect-panel-connect-first = Conecta antes Jira, GitHub, GitLab, Trello o YouTrack.
connect-panel-connect = Conectar
connect-panel-conn = Cuenta
connect-panel-repo = Repositorio
connect-panel-project = Proyecto
connect-panel-board = Tablero
connect-panel-choose = Elegir
connect-panel-search = Buscar
connect-panel-asking = Preguntando…
connect-panel-no-places = Esta clave no ve ninguno.
connect-panel-none-found = Sin resultados
connect-panel-pulls = Traer también pull requests
connect-panel-merges = Traer también merge requests
connect-panel-columns = Cada columna, en { $name }
connect-panel-nothing = Nada
connect-panel-create = Crear allí las tarjetas nuevas
connect-panel-off = Dejar de sincronizar
connect-panel-bring = Traer tareas
connect-panel-bring-n =
    { $n ->
        [one] Traer 1 tarea
       *[other] Traer { $n } tareas
    }
connect-state-label = Etiqueta «{ $name }»

# Ajustes › Integraciones
connect-tasks = Tareas
connect-notices = Avisos
connect-card-jira = Incidencias de tus proyectos, en la nube o en tu servidor.
connect-card-github = Issues y pull requests de tus repositorios.
connect-card-gitlab = Issues y merge requests, también en tu servidor.
connect-card-trello = Listas y tarjetas, con sus subtareas.
connect-card-youtrack = Incidencias de tus proyectos.
connect-card-channel = Avisos en un canal.
connect-card-teams = Avisos en un canal, con Workflows.
connect-field-address-of = Dirección: { $example }
connect-field-address-own = Dirección, si no es { $home }
connect-field-email = Correo (vacío si es tu servidor)
connect-field-key = Clave
connect-field-token = Token
connect-field-webhook = Dirección del webhook
connect-field-missing = Falta la clave.
connect-where-key = Crear la clave
connect-where-webhook = Cómo se crea
connect-key-missing = Falta la clave en este equipo
connect-put-key = Poner la clave
connect-quit = ¿Quitar { $name }?
connect-quit-tasks-stay = Las tareas se quedan y dejan de sincronizarse.

# Página de un canal
connect-chan-channel = Canal
connect-chan-elsewhere = Avisa otro equipo
connect-chan-from-here = Avisar desde este
connect-chan-test = Enviar una prueba
connect-chan-sent = Enviado
connect-chan-what = Qué se avisa
connect-chan-where = De dónde
connect-event-due = Una tarea vence
connect-event-new = Tarea nueva
connect-event-done = Tarea hecha
connect-event-comment = Comentario nuevo
connect-event-trouble = Falla una copia o la sincronización
connect-scope = Páginas
connect-scope-all = Toda la libreta
connect-scope-page = { $name } y sus subpáginas
connect-scope-gone = Una página que ya no está

# Apps de este equipo que envían páginas
connect-apps = Apps de este equipo
connect-apps-allow = Dejar que otras apps envíen páginas
connect-apps-ask = Folio pregunta la primera vez que una lo intenta.
connect-apps-revoke = Quitar permiso
connect-apps-sent =
    { $n ->
        [0] Sin páginas en esta libreta
        [one] Ha creado 1 página
       *[other] Ha creado { $n } páginas
    }
connect-app-notify = «{ $name }» quiere enviar páginas a Folio.
connect-app-send = ¿Dejar que «{ $name }» envíe páginas?
connect-app-send-note = Podrá crear páginas en la libreta abierta y cambiar las que cree.
connect-app-change = ¿Dejar que «{ $name }» cambie «{ $page }»?
connect-app-change-note = Antes se guarda una versión en el historial.
connect-add-channel = Añadir otro canal
connect-say-comment = { $n ->
    [one] Comentario nuevo en «{ $page }»
   *[other] { $n } comentarios nuevos en «{ $page }»
}
