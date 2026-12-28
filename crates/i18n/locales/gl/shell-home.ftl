shell-home-tasks = { $count ->
        [one] { $count } tarefa
       *[other] { $count } tarefas
    }
shell-home-events = { $count ->
        [one] { $count } evento
       *[other] { $count } eventos
    }
shell-home-more-tasks = { $count ->
        [one] máis de { $count } tarefa
       *[other] máis de { $count } tarefas
    }
shell-home-more-events = { $count ->
        [one] máis de { $count } evento
       *[other] máis de { $count } eventos
    }
shell-home-all-done = Todas as tarefas de hoxe, feitas.
shell-home-nothing-left = Non che queda nada para hoxe.
shell-home-nothing-today = Non tes nada para hoxe.
shell-home-lead-fresh = Hoxe tes
shell-home-lead-one-left = Hoxe quédache
shell-home-lead-more-left = Hoxe quédanche
shell-home-and = e
shell-home-all-done-one-left = Todas as tarefas de hoxe, feitas. Quédache
shell-home-all-done-more-left = Todas as tarefas de hoxe, feitas. Quédanche
shell-home-image-open-failed = Non se puido abrir a túa imaxe de Inicio; volve estar a paisaxe.
shell-home-image-use = Usar en Inicio
shell-home-image-no-folder = Folio non ten onde gardar a imaxe.
shell-home-image-cannot-open = Folio non pode abrir esa imaxe. Proba con outra: PNG, JPG, WebP, GIF ou BMP, de ata 64 MB.
shell-home-frame-hint = Arrastra a imaxe arriba ou abaixo
shell-home-customise = Personalizar
shell-home-image-stored = Folio garda unha copia neste equipo, sen cifrar e fóra das túas libretas.
shell-home-image-copying = Copiando a imaxe…
shell-home-image-change = Cambiar…
shell-home-image-own = Usar unha imaxe túa…
shell-home-frame = Encadrar
shell-home-back-to-landscape = Volver á paisaxe
shell-home-your-image = A túa imaxe
shell-home-nothing-to-frame = É tan ancha que xa se ve toda a súa altura: non hai nada que encadrar.
shell-home-scene = Escena
shell-home-color = Cor
shell-home-motion-still = Quieto: «Reducir movemento» está activado en Axustes.
shell-home-motion-image = A imaxe segue un pouco o rato.
shell-home-motion-landscape = A paisaxe móvese a modo e segue un pouco o rato.
shell-home-motion = Movemento
shell-home-new-event-placeholder = Novo evento… proba «cea mañá 21:00»
shell-home-new-task-placeholder = Nova tarefa… proba «mañá», p1, #etiqueta
shell-home-task-note = Tarefa
shell-home-all-day = Todo o día
shell-home-until = Ata as { $time }
shell-home-join = Unirse
shell-home-join-to = Unirse a { $name }
shell-home-prio-highest = Prioridade moi alta
shell-home-prio-high = Prioridade alta
shell-home-prio-medium = Prioridade media
shell-home-prio-low = Prioridade baixa
shell-home-prio-lowest = Prioridade moi baixa
shell-home-task-hint = Enter engádea a «{ $inbox }» · Esc pecha · { $shortcut } abre Tarefas
shell-home-event-hint = Enter créao no teu primeiro calendario (con hora, ou de todo o día) · Esc pecha
shell-home-add-task = Engadir tarefa
shell-home-open-calendar = Abrir o calendario
shell-home-loading = Cargando o teu día…
shell-home-create-event = Crear un evento
shell-home-nothing-today-block = Non hai tarefas nin eventos para hoxe.
shell-home-open-tasks = Tarefas pendentes
shell-home-view-open-tasks = { $count ->
        [one] Ver a tarefa pendente
       *[other] Ver as { $count } tarefas pendentes
    }
shell-home-next-days = Próximos días
shell-home-notes-of = Notas do { $date }
shell-home-keep-writing = Seguir escribindo
shell-home-view-recent = Ver recentes
shell-home-no-notes-that-day = Non se editou ningunha nota ese día.
shell-home-no-notes-yet = Aínda non editaches ningunha nota.
shell-home-legend-events = Eventos
shell-home-legend-notes = Notas editadas
shell-home-capture-note = Nota
shell-home-capture-event = Evento
shell-home-quick-capture = Captura rápida
shell-home-empty-title = A túa libreta está baleira
shell-home-empty-detail = Crea a túa primeira nota ou engade unha tarefa coa captura rápida.
shell-home-create-note = Crear unha nota
shell-home-part-calendar = Calendario
shell-home-part-favorites = Favoritas
shell-home-part-roots = Páxinas principais
shell-home-part-search = Buscar
shell-home-part-clock = Reloxo
shell-home-part-notebook = Estado da libreta
shell-home-part-news = Novidades da versión
shell-home-part-tip = Consello do día
shell-home-part-up = Subir
shell-home-part-to-main = Pasar á columna principal
shell-home-part-to-side = Pasar á columna lateral
shell-home-part-remove = Quitar
shell-home-arrange = Personalizar Inicio
shell-home-arrange-reset = Como viña
shell-home-arrange-add = Engadir
shell-home-arrange-all = Xa están todos.
shell-home-favorites-none = Engádeas desde o menú de cada páxina.
shell-home-search-notebook = Buscar na libreta
shell-home-notebook-pages = { $count ->
    [one] { $count } páxina
   *[other] { $count } páxinas
}
shell-home-notebook-tasks = { $count ->
    [one] { $count } tarefa aberta
   *[other] { $count } tarefas abertas
}
shell-home-notebook-locked = Con contrasinal
shell-home-notebook-plain = Sen contrasinal
shell-home-notebook-cloud = En Folio Cloud
shell-home-notebook-backup = Última copia: { $when }
shell-home-news-title = Novidades de Folio { $version }
shell-home-news-1 = Modelos e bloques sincronizados.
shell-home-news-2 = Os PDF, os vídeos e o audio vense dentro da páxina.
shell-home-news-3 = Máis cores de realce, a túa e un tema OLED.
shell-home-news-4 = Inicio ao teu gusto.
shell-home-news-all = Todas as novidades
shell-home-tip-1 = Escribe «/» nunha liña baleira para ver todos os bloques.
shell-home-tip-2 = Escribe «@» para ligar outra páxina.
shell-home-tip-3 = [search] busca desde calquera pantalla.
shell-home-tip-4 = «Chamar a Ana mañá ás 10» crea a tarefa coa súa data e a súa hora.
shell-home-tip-5 = Arrastra unha páxina da árbore ao texto e queda como ligazón.
shell-home-tip-6 = Abre Quill con [quill] e pregúntalle por algo da túa libreta.
shell-home-tip-7 = Calquera páxina pódese gardar como modelo desde o seu menú.
shell-home-tip-8 = Un bloque sincronizado cámbiase á vez en todas as súas páxinas.
shell-home-tip-9 = O historial de cada páxina está no panel dereito.
shell-home-tip-10 = Selecciona texto para ver a barra de formato.
shell-home-tip-11 = [zen] deixa só o texto na pantalla.
shell-home-tip-12 = Os atallos cámbianse en Axustes › Atallos.
shell-home-part-shortcuts = Accesos
shell-home-part-music = Música
shell-home-part-repeats = Repítese
shell-home-part-bookmarks = Marcadores
shell-home-part-databases = Bases de datos
shell-home-part-activity = Actividade
shell-home-go-graph = Grafo
shell-home-go-templates = Modelos
shell-home-go-folder = Cartafol
shell-home-go-import = Importar
shell-home-go-sync = Sincronizar
shell-home-go-lock = Bloquear
shell-home-go-settings = Axustes
shell-home-quill-tasks = Por que tarefa empezo?
shell-home-quill-week = Resume a miña semana
shell-home-quill-notes = Que deixei a medias?
shell-home-quill-open = Outra pregunta
shell-home-music-open = Escoller música
shell-home-music-connect = Conectar Spotify
shell-home-cloud-why = Os teus cadernos en todos os teus equipos, cifrados.
shell-home-cloud-in = Entrar
shell-home-cloud-here = Este caderno só está aquí
shell-home-cloud-conflict = Dous cambios á vez
shell-home-cloud-open = Conta
shell-home-repeats-none = Ningunha tarefa se repite.
shell-home-bookmarks-none = Aínda non hai marcadores.
shell-home-databases-none = Aínda non hai bases de datos.
shell-home-activity-none = Aínda non pasou nada.
shell-home-did-edit = Editada
shell-home-did-create = Creada
shell-home-did-trash = Ao lixo
shell-home-did-task = Tarefa feita
shell-home-columns = Columnas
shell-home-columns-auto = Automático
shell-home-columns-one = Unha
shell-home-columns-two = Dúas
shell-home-clock-twelve = 12 horas
shell-home-clock-seconds = Segundos
shell-home-clock-zone = Fuso horario
shell-home-clock-am = a. m.
shell-home-clock-pm = p. m.
shell-home-database-rows = { $count ->
        [one] { $count } fila
       *[other] { $count } filas
    }
shell-home-part-links = Conexións
shell-home-part-weather = O tempo
shell-home-links-connect = Conectar Jira, GitHub…
shell-home-notebook-folders = { $count ->
    [one] { $count } cartafol
   *[other] { $count } cartafoles
}
shell-home-notebook-done = { $count ->
    [one] { $count } tarefa feita
   *[other] { $count } tarefas feitas
}
