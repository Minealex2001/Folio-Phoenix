# Tareas de otros servicios y avisos a un canal (crates/connect)
connect-err-address = Ese enderezo non vale.
connect-err-key = A clave non vale ou non ten permiso.
connect-err-gone = Non está, ou esta clave non pode velo.
connect-err-busy = Demasiadas peticións. Folio téntao outra vez máis tarde.
connect-err-no-way = Alí non se pode pasar a ese estado desde o que ten.
connect-err-refused = Non o aceptou (erro { $status }).
connect-err-refused-why = Non o aceptou: { $why }
connect-err-network = Non contesta. Comproba a conexión e o enderezo.
connect-err-odd = Contestou algo que Folio non entende.
connect-state-open = Aberta
connect-state-closed = Pechada

connect-err-here = Non se puido gardar na libreta.
connect-no-key = Falta a clave de { $name } neste equipo. Ponna en Integracións.
connect-synced =
    { $came ->
        [0] Ao día
        [one] Chegou 1 tarefa
       *[other] Chegaron { $came } tarefas
    }{ $changed ->
        [0] { "" }
        [one] { " " }· 1 cambio
       *[other] { " " }· { $changed } cambios
    }
connect-retry = Tentar de novo
connect-done = Listo
connect-remove = Quitar

# Avisos: lo que llega al canal
connect-say-hello = Folio avisará aquí do que escollas.
connect-say-test = Proba de Folio.
connect-say-due = Vence: { $title } ({ $page })
connect-say-new = Tarefa nova: { $title } ({ $page })
connect-say-done = Feita: { $title } ({ $page })
connect-say-due-many = Vencen { $n } tarefas.
connect-say-new-many = { $n } tarefas novas.
connect-say-done-many = { $n } tarefas feitas.
connect-say-copy-failed = Fallou unha copia de seguranza.
connect-say-sync-failed = A sincronización detívose.

# Tablero
connect-menu = Traer tarefas de…
connect-menu-linked = Tarefas de { $name }…
connect-pill-bad = con problemas
connect-pill-tip = Sincronizar con { $name }
connect-ago-now = agora
connect-ago-min = hai { $n } min
connect-ago-hours = hai { $n } h
connect-card-pull = { $key } · pull request
connect-clash = En conflito
connect-clash-here = Aquí: { $text }
connect-clash-there = En { $name }: { $text }
connect-clash-keep-here = Aquí
connect-clash-text = este texto
connect-clash-other-text = outro texto

# Panel «Traer tareas de…»
connect-panel-title = Traer tarefas de { $name }
connect-panel-title-none = Traer tarefas
connect-panel-not-yours = Sincronízao outra persoa.
connect-panel-connect-first = Conecta antes Jira, GitHub, GitLab, Trello ou YouTrack.
connect-panel-connect = Conectar
connect-panel-conn = Conta
connect-panel-repo = Repositorio
connect-panel-project = Proxecto
connect-panel-board = Taboleiro
connect-panel-choose = Escoller
connect-panel-search = Buscar
connect-panel-asking = Preguntando…
connect-panel-no-places = Esta clave non ve ningún.
connect-panel-none-found = Sen resultados
connect-panel-pulls = Traer tamén pull requests
connect-panel-merges = Traer tamén merge requests
connect-panel-columns = Cada columna, en { $name }
connect-panel-nothing = Nada
connect-panel-create = Crear alí as tarxetas novas
connect-panel-off = Deixar de sincronizar
connect-panel-bring = Traer tarefas
connect-panel-bring-n =
    { $n ->
        [one] Traer 1 tarefa
       *[other] Traer { $n } tarefas
    }
connect-state-label = Etiqueta «{ $name }»

# Ajustes › Integraciones
connect-tasks = Tarefas
connect-notices = Avisos
connect-card-jira = Incidencias dos teus proxectos, na nube ou no teu servidor.
connect-card-github = Issues e pull requests dos teus repositorios.
connect-card-gitlab = Issues e merge requests, tamén no teu servidor.
connect-card-trello = Listas e tarxetas, coas súas subtarefas.
connect-card-youtrack = Incidencias dos teus proxectos.
connect-card-channel = Avisos nunha canle.
connect-card-teams = Avisos nunha canle, con Workflows.
connect-field-address-of = Enderezo: { $example }
connect-field-address-own = Enderezo, se non é { $home }
connect-field-email = Correo (baleiro se é o teu servidor)
connect-field-key = Clave
connect-field-token = Token
connect-field-webhook = Enderezo do webhook
connect-field-missing = Falta a clave.
connect-where-key = Crear a clave
connect-where-webhook = Como se crea
connect-key-missing = Falta a clave neste equipo
connect-put-key = Poñer a clave
connect-quit = Quitar { $name }?
connect-quit-tasks-stay = As tarefas quedan e deixan de sincronizarse.

# Página de un canal
connect-chan-channel = Canle
connect-chan-elsewhere = Avisa outro equipo
connect-chan-from-here = Avisar desde este
connect-chan-test = Enviar unha proba
connect-chan-sent = Enviado
connect-chan-what = Que se avisa
connect-chan-where = De onde
connect-event-due = Unha tarefa vence
connect-event-new = Tarefa nova
connect-event-done = Tarefa feita
connect-event-comment = Comentario novo
connect-event-trouble = Falla unha copia ou a sincronización
connect-scope = Páxinas
connect-scope-all = Toda a libreta
connect-scope-page = { $name } e as súas subpáxinas
connect-scope-gone = Unha páxina que xa non está

# Apps de este equipo que envían páginas
connect-apps = Apps deste equipo
connect-apps-allow = Deixar que outras apps envíen páxinas
connect-apps-ask = Folio pregunta a primeira vez que unha o tenta.
connect-apps-revoke = Quitar permiso
connect-apps-sent =
    { $n ->
        [0] Sen páxinas nesta libreta
        [one] Creou 1 páxina
       *[other] Creou { $n } páxinas
    }
connect-app-notify = «{ $name }» quere enviar páxinas a Folio.
connect-app-send = Deixar que «{ $name }» envíe páxinas?
connect-app-send-note = Poderá crear páxinas na libreta aberta e cambiar as que cree.
connect-app-change = Deixar que «{ $name }» cambie «{ $page }»?
connect-app-change-note = Antes gárdase unha versión no historial.
connect-add-channel = Engadir outra canle
connect-say-comment = { $n ->
    [one] Comentario novo en «{ $page }»
   *[other] { $n } comentarios novos en «{ $page }»
}
