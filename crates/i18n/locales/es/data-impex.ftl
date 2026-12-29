# Importar y exportar: diálogos, progreso y resúmenes.

data-impex-n-pages = { $count ->
        [one] { $count } página
       *[other] { $count } páginas
    }
data-impex-n-blocks = { $count ->
        [one] { $count } bloque
       *[other] { $count } bloques
    }
data-impex-n-attachments = { $count ->
        [one] { $count } adjunto
       *[other] { $count } adjuntos
    }
data-impex-n-databases = { $count ->
        [one] { $count } base de datos
       *[other] { $count } bases de datos
    }
data-impex-n-canvases = { $count ->
        [one] { $count } lienzo (.canvas), cada uno en su página.
       *[other] { $count } lienzos (.canvas), cada uno en su página.
    }
data-impex-n-evernote = { $count ->
        [one] Leído de Evernote: { $count } nota.
       *[other] Leído de Evernote: { $count } notas.
    }
data-impex-n-keep = { $count ->
        [one] Leído de Google Keep: { $count } nota.
       *[other] Leído de Google Keep: { $count } notas.
    }
data-impex-n-trello = { $count ->
        [one] Leído de Trello: { $count } tablero.
       *[other] Leído de Trello: { $count } tableros.
    }
data-impex-n-sections = { $count ->
        [one] { $count } sección nueva.
       *[other] { $count } secciones nuevas.
    }
data-impex-n-pages-bare = { $count ->
        [one] { $count } página
       *[other] { $count } páginas
    }
data-impex-spoken-list = { $rest } o { $last }
data-impex-under-tenth = menos de 0,1 s
data-impex-old-pw-placeholder = Contraseña del Folio anterior
data-impex-export-here = Exportar aquí
data-impex-export-failed = No se pudo exportar
data-impex-size-in-time = { $size } en { $time }
data-impex-export-approx = Lo que se exportó de forma aproximada:
data-impex-export-cancelled = Exportación cancelada
data-impex-saved-to = Guardado en { $path }
data-impex-export-skipped = Lo que no se pudo exportar:
data-impex-export-done = Exportación terminada
data-impex-no-half-file = No se ha dejado ningún archivo a medias.
data-impex-what-you-chose = Lo que has elegido
data-impex-is-notebook = { $name } es una libreta entera (o la trae dentro). Las libretas se importan como una libreta nueva; esta no se toca.
data-impex-only-loose = Aquí solo se añaden páginas sueltas: archivos Markdown (.md), de texto (.txt), páginas web (.html) o tablas (.csv).
data-impex-default-name = archivos
data-impex-wrapper-title = Importado · { $name }
data-impex-writer-stopped = el proceso de escritura se ha detenido
data-impex-no-notebook-made = No se ha creado ninguna libreta.
data-impex-is-obsidian = Reconocido como bóveda de Obsidian.
data-impex-import-approx = Lo que se importó de forma aproximada:
data-impex-per-teamspace = En libretas nuevas, una por teamspace («{ $name }»), sin cifrar: puedes cifrarlas en Ajustes.
data-impex-new-notebook-plain = En la libreta nueva «{ $name }», sin cifrar.
data-impex-import-done = Importación terminada
data-impex-import-cancelled = Importación cancelada
data-impex-no-page-made = No se ha creado ninguna página.
data-impex-import-skipped = Lo que no se importó:
data-impex-import-failed = No se pudo importar
data-impex-search-here = Buscar aquí
data-impex-stage-checking-pw = Comprobando la contraseña
data-impex-stage-prep-encrypt = Preparando el cifrado de la libreta nueva
data-impex-stage-reading = Descifrando y leyendo la libreta
data-impex-stage-pages = Copiando páginas
data-impex-stage-attachments = Copiando adjuntos
data-impex-old-wrong-pw = La contraseña no es correcta. Es la que usabas para abrir esta libreta en el Folio anterior.
data-impex-old-kept = La libreta del Folio anterior sigue donde estaba, sin cambios.
data-impex-old-new-encrypted = En la libreta nueva «{ $name }», cifrada con la misma contraseña.
data-impex-old-dup-ids = { $count ->
        [one] { $count } bloque con identificador vacío o repetido recibió uno nuevo
       *[other] { $count } bloques con identificador vacío o repetido recibieron uno nuevo
    }
data-impex-old-tree-unreadable = el orden de las páginas no se pudo leer: van por orden de creación
data-impex-old-pages-failed = { $count ->
        [one] { $count } página dañada llegó vacía
       *[other] { $count } páginas dañadas llegaron vacías
    }
data-impex-old-att-missing = { $count ->
        [one] { $count } adjunto citado en bloques que no estaba en la carpeta
       *[other] { $count } adjuntos citados en bloques que no estaban en la carpeta
    }
data-impex-old-att-failed = { $count ->
        [one] { $count } adjunto que no se pudo leer
       *[other] { $count } adjuntos que no se pudieron leer
    }
data-impex-old-done = Libreta importada
data-impex-stage-preparing = Preparando
data-impex-old-brought = Se ha traído: páginas y subpáginas con su orden, bloques, tareas, la papelera y los adjuntos.
data-impex-old-no-folder = No se ha encontrado la carpeta del Folio anterior en este equipo. Si la tienes en otro sitio, elígela con «Otra carpeta…».
data-impex-old-none = No hay libretas del Folio anterior en esta carpeta.
data-impex-old-encrypted = Cifrada
data-impex-old-changed = cambiada el { $day }/{ $month }/{ $year }
data-impex-old-format = formato antiguo
data-impex-searched-in = Buscado en { $path }
data-impex-old-type-pw = Escribe la contraseña con la que abrías esta libreta en el Folio anterior.
data-impex-old-checking = Comprobando la contraseña… (puede tardar unos segundos)
data-impex-old-encrypt-new = Cifrar la libreta nueva con esta misma contraseña
data-impex-old-not-encrypted = Esta libreta no estaba cifrada: no hace falta contraseña. La libreta nueva quedará sin cifrar (puedes cifrarla después en Ajustes).
data-impex-old-will-bring = Se trae: páginas y subpáginas con su orden, bloques, tareas, la papelera y los adjuntos.
data-impex-old-wont-bring = Todavía no se trae: comentarios, plantillas, conversaciones con Quill, conexiones de integraciones ni el historial de versiones.
data-impex-old-untouched = La libreta del Folio anterior no se modifica: sigue donde está.
data-impex-scope-page = Esta página
data-impex-scope-tree = Esta página y sus subpáginas
data-impex-scope-all = Toda la libreta
data-impex-what-export = Qué exportar
data-impex-format = Formato
data-impex-old-plain = Sin cifrar
data-impex-old-encrypt-new-detail = Recomendado. Si lo quitas, la libreta nueva quedará sin cifrar en este equipo.
data-impex-scope-page-detail = «{ $title }», sin sus subpáginas.
data-impex-scope-tree-detail = Una carpeta que reproduce el árbol de páginas.
data-impex-scope-all-detail = Todas las páginas de «{ $name }».
data-impex-zip = Comprimir en un archivo ZIP
data-impex-export-pw = Contraseña de la libreta
data-impex-warn-encrypted = Esta libreta está cifrada, pero lo exportado NO lo estará: cualquiera que tenga los archivos podrá leerlos.
data-impex-warn-plain = Lo exportado no está cifrado: cualquiera que tenga los archivos podrá leerlos.
data-impex-prev-folio = Folio anterior
data-impex-loose-pages = Páginas sueltas
data-impex-note-pages = Para traer una libreta entera (OneNote, Evernote, Notion, Obsidian, el Folio anterior…) se crea una libreta nueva: usa «Importar una libreta». No se sobrescribe nada. Nada se descarga de internet.
data-impex-cancelling = Cancelando…
data-impex-preparing = Preparando…
data-impex-loose-pages-detail = Archivos Markdown (.md), de texto (.txt), páginas web (.html) o tablas (.csv). Cada archivo pasa a ser una página de esta libreta.
data-impex-cancel-note-old = Puedes cancelar: no quedará nada a medias. La libreta del Folio anterior no se modifica.
data-impex-cancel-note = Puedes cancelar: no quedará nada a medias.
data-impex-ts-sections-new = Cada teamspace como una sección de la libreta nueva
data-impex-ts-own = Cada teamspace en su propia libreta
data-impex-section-new = Se creará una libreta nueva, «{ $title }», con las páginas de esta sección y todo lo que tienen dentro: bloques, adjuntos y propiedades.
data-impex-section-warn-enc = La libreta nueva se crea sin cifrar: puedes cifrarla después en Ajustes. Si algo falla o cancelas, esta libreta se queda como estaba.
data-impex-section-warn-plain = La libreta nueva se crea sin cifrar (puedes cifrarla en Ajustes). Si algo falla o cancelas, esta libreta se queda como estaba.
data-impex-process-stopped = el proceso se ha detenido
data-impex-section-kept = Esta libreta se queda como estaba; no se ha creado ninguna libreta.
data-impex-section-trashed = La sección está en la papelera de esta libreta (30 días).
data-impex-section-trash-failed = La libreta nueva está hecha, pero la sección no se pudo mandar a la papelera y sigue aquí: { $error }
data-impex-section-done = Sección pasada a una libreta nueva
data-impex-cancelled = Cancelado
data-impex-exporting = Exportando…
data-impex-pick-notebook = Elige la libreta que quieres traer.
data-impex-unlock-title = Desbloquear «{ $name }»
data-impex-notion-title = Importar de Notion
data-impex-moving = Pasando a una libreta nueva…
data-impex-export-title = Exportar
data-impex-is-nb-title = Esto es una libreta
data-impex-pages-title = Importar páginas
data-impex-import-title-plain = Importar
data-impex-export-btn = Exportar…
data-impex-create-notebook = Crear una libreta nueva
data-impex-import-notebook = Importar una libreta…
data-impex-pick-files = Elegir archivos…
data-impex-pick-folder = Elegir carpeta…
data-impex-other-folder = Otra carpeta…
data-impex-checking = Comprobando…
data-impex-open-notebook = Abrir libreta
data-impex-importing = Importando…
data-impex-old-to-new = Del Folio anterior a una libreta nueva.
data-impex-import-title = Importar «{ $name }»
data-impex-notion-sub = { $count ->
        [one] La exportación trae { $count } teamspace. Elige cuál importar y dónde.
       *[other] La exportación trae { $count } teamspaces. Elige cuáles importar y dónde.
    }
data-impex-move = Pasar a una libreta nueva
data-impex-export-sub = { $formats }, en tu equipo.
data-impex-pages-sub = Añade páginas sueltas a «{ $name }».
data-impex-ts-sections-detail = Lo normal: todo junto, Quill lo ve todo.
data-impex-ts-sections-here = Cada teamspace como una sección de esta libreta
data-impex-ts-own-detail = Separadas: contraseña, bloqueo y memoria de Quill propios. Se crean sin cifrar.
data-impex-section-trash = Cuando esté lista, la sección pasará a la papelera de esta libreta, donde se puede recuperar durante 30 días.
data-impex-section-failed = No se pudo pasar la sección
data-impex-section-default = Sección
data-impex-zip-detail = Un solo archivo, cómodo para guardar o enviar.
data-impex-old-readonly = Folio solo lee estas libretas: se quedan donde están, sin cambios. Lo que elijas se copia a una libreta nueva.
data-impex-wait = Espera a que termine de importar o exportar.
data-impex-from-title = ¿De dónde vienes?
data-impex-from-sub = Lo que traigas va a una libreta nueva.
data-impex-from-old = También las libretas cifradas
data-impex-from-notion = Conectar o un ZIP
data-impex-from-notion-web = El ZIP que exporta
data-impex-from-onenote = .one, .onepkg o ZIP
data-impex-from-obsidian = La carpeta de la bóveda
data-impex-from-others = Otros
data-impex-from-files = Archivos
data-impex-from-files-detail = Markdown, HTML, texto, CSV
data-impex-from-folder = Una carpeta
data-impex-from-folder-detail = Con sus subcarpetas
data-impex-from-backup = Copia de Folio
data-impex-from-offline = Nada se descarga de internet.
data-impex-notion-zip-title = ZIP de Notion
data-impex-notion-step-1 = En Notion, abre Ajustes › General › «Exportar todo el contenido del espacio de trabajo».
data-impex-notion-step-3 = Notion te manda un enlace al correo. Descarga el ZIP y elígelo aquí.
data-impex-onenote-step-1 = En el navegador, abre OneNote para la web y tus libretas.
data-impex-onenote-step-2 = Clic derecho en una › «Exportar bloc de notas».
data-impex-onenote-step-3 = Elige aquí el ZIP. También valen .one y .onepkg.
data-impex-onenote-note = OneNote solo lo ofrece en las cuentas personales de OneDrive.
data-impex-evernote-step-1 = En Evernote para ordenador, abre la lista de libretas.
data-impex-evernote-step-2 = Menú «…» de una libreta › «Exportar libreta…» › ENEX.
data-impex-evernote-step-3 = Elige aquí el archivo. Puedes elegir varios.
data-impex-from-word = .docx, también de Google Docs
data-impex-from-keep = La descarga de Google Takeout
data-impex-from-trello = Tableros exportados (.json)
data-impex-word-step-1 = De Word, el documento tal cual (.docx). Uno .doc antiguo, guárdalo antes como .docx.
data-impex-word-step-2 = De Google Docs: Archivo › Descargar › Microsoft Word (.docx).
data-impex-word-step-3 = Elige aquí los documentos, o un ZIP con varios.
data-impex-keep-step-1 = En takeout.google.com, deja marcado solo Keep y pulsa «Siguiente paso».
data-impex-keep-step-2 = Crea la exportación. Google te avisa por correo cuando está lista: descarga el ZIP.
data-impex-keep-step-3 = Elígelo aquí, sin descomprimir.
data-impex-trello-step-1 = En Trello, abre el tablero y su menú «…».
data-impex-trello-step-2 = «Imprimir, exportar y compartir» › exportar como JSON. Guarda el archivo.
data-impex-trello-step-3 = Elígelo aquí: varios a la vez, o el ZIP de un espacio de trabajo entero.
data-impex-obsidian-step-1 = La bóveda es una carpeta de tu equipo: la que tiene dentro «.obsidian».
data-impex-obsidian-step-2 = Elígela aquí.
data-impex-notion-how = ¿Cómo lo traemos?
data-impex-notion-connect = Conectar con Notion
data-impex-notion-connect-detail = Con los tipos de cada columna, las vistas y los comentarios. Usa internet.
data-impex-notion-more = Trae más
data-impex-notion-zip = Un ZIP exportado
data-impex-notion-zip-detail = Sin internet. Conserva los espacios de equipo.
data-impex-note-new = Se creará una libreta nueva con lo importado, sin cifrar (puedes cifrarla después en Ajustes). Nada se descarga de internet.
data-impex-is-notion = Reconocido como exportación de Notion.
data-impex-notion-step-2 = Formato «HTML», que trae más que «Markdown y CSV» (también vale). Si sale «Incluir páginas privadas», actívalo.
data-impex-notion-reads = Folio solo lee: no cambia nada allí.
data-impex-notion-token-1 = Abre la página de permisos de Notion.
data-impex-notion-token-2 = Pulsa «New token», ponle un nombre y elige 7 días.
data-impex-notion-token-3 = «Create token», cópialo y pégalo aquí.
data-impex-notion-open = Abrir Notion
data-impex-notion-paste = Pega el permiso
data-impex-notion-refused = Notion no lo acepta. Cópialo entero o crea otro.
data-impex-notion-expired = Notion ya no acepta el permiso. Crea otro para seguir.
data-impex-notion-offline = No hay conexión con Notion.
data-impex-notion-disk = No se pudo guardar en el disco: { $error }
data-impex-notion-said = Notion ha contestado con un error ({ $error }).
data-impex-notion-nothing = Ese permiso no llega a ninguna página.
data-impex-notion-listing = { $count ->
        [one] { $count } página encontrada…
       *[other] { $count } páginas encontradas…
    }
data-impex-notion-keyring = Se guarda en el llavero de este equipo y se borra al terminar.
data-impex-notion-memory = Este equipo no tiene llavero: el permiso se olvida al cerrar Folio.
data-impex-notion-owner = En los planes gratis y Business, de serie solo puede crearlo quien es propietario del espacio.
data-impex-notion-half = Quedó a medias. Con el permiso, sigue donde iba.
data-impex-notion-discard = Descartar lo traído
data-impex-notion-pick = ¿Qué quieres traer?
data-impex-notion-pick-sub = Las páginas de primer nivel, con todo lo de dentro.
data-impex-notion-each = Cada una llega como
data-impex-notion-as-section = Sección
data-impex-notion-as-page = Página
data-impex-notion-new = libreta nueva
data-impex-notion-bring = Traer
data-impex-notion-bringing = Trayendo de Notion
data-impex-notion-meanwhile = Puedes cerrar esto y seguir con lo tuyo.
data-impex-notion-making = Haciendo la libreta…
data-impex-notion-of = { $done } de { $total } páginas
data-impex-notion-left = { $count ->
        [one] queda alrededor de { $count } min
       *[other] quedan unos { $count } min
    }
data-impex-notion-waiting = Sin conexión: sigue al volver.
data-impex-notion-stopping = Deteniendo…
data-impex-notion-stop = Detener
data-impex-notion-behind = Seguir en segundo plano
data-impex-notion-halted = La importación de Notion quedó a medias
data-impex-notion-ready = { $count ->
        [one] Notion: { $count } página en una libreta nueva
       *[other] Notion: { $count } páginas en una libreta nueva
    }
data-impex-notion-see = Ver
data-impex-notion-not-forgotten = El permiso no se pudo borrar del llavero: quítalo en Notion.
data-impex-notion-revoke = Quitarlo en Notion
data-impex-here = Ya está aquí
data-impex-here-of = Tu { $app } ya está aquí
data-impex-word-pages = { $count ->
        [one] página
       *[other] páginas
    }
data-impex-word-databases = { $count ->
        [one] base de datos
       *[other] bases de datos
    }
data-impex-word-files = { $count ->
        [one] archivo
       *[other] archivos
    }
data-impex-changed = { $count ->
        [one] Una cosa ha cambiado un poco
       *[other] { $count } cosas han cambiado un poco
    }
data-impex-left-out = { $count ->
        [one] Una cosa se ha quedado fuera
       *[other] { $count } cosas se han quedado fuera
    }
data-impex-notion-cut = Se quedó a medias
data-impex-notion-go-on = Seguir
data-impex-notion-halted-kept = Lo traído está guardado.
data-impex-notion-forgotten = Permiso borrado de este equipo
data-impex-of-pages = de { $total } páginas
data-impex-of = de { $total }
