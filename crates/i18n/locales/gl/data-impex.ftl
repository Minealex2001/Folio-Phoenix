# Importar y exportar: diálogos, progreso y resúmenes.

data-impex-n-pages = { $count ->
        [one] { $count } páxina
       *[other] { $count } páxinas
    }
data-impex-n-blocks = { $count ->
        [one] { $count } bloque
       *[other] { $count } bloques
    }
data-impex-n-attachments = { $count ->
        [one] { $count } anexo
       *[other] { $count } anexos
    }
data-impex-n-databases = { $count ->
        [one] { $count } base de datos
       *[other] { $count } bases de datos
    }
data-impex-n-canvases = { $count ->
        [one] { $count } lenzo (.canvas), cada un na súa páxina.
       *[other] { $count } lenzos (.canvas), cada un na súa páxina.
    }
data-impex-n-evernote = { $count ->
        [one] Lido de Evernote: { $count } nota.
       *[other] Lido de Evernote: { $count } notas.
    }
data-impex-n-keep = { $count ->
        [one] Lido de Google Keep: { $count } nota.
       *[other] Lido de Google Keep: { $count } notas.
    }
data-impex-n-trello = { $count ->
        [one] Lido de Trello: { $count } taboleiro.
       *[other] Lido de Trello: { $count } taboleiros.
    }
data-impex-n-sections = { $count ->
        [one] { $count } sección nova.
       *[other] { $count } seccións novas.
    }
data-impex-n-pages-bare = { $count ->
        [one] { $count } páxina
       *[other] { $count } páxinas
    }
data-impex-spoken-list = { $rest } ou { $last }
data-impex-under-tenth = menos de 0,1 s
data-impex-old-pw-placeholder = Contrasinal do Folio anterior
data-impex-export-here = Exportar aquí
data-impex-export-failed = Non se puido exportar
data-impex-size-in-time = { $size } en { $time }
data-impex-export-approx = O que se exportou de forma aproximada:
data-impex-export-cancelled = Exportación cancelada
data-impex-saved-to = Gardado en { $path }
data-impex-export-skipped = O que non se puido exportar:
data-impex-export-done = Exportación rematada
data-impex-no-half-file = Non quedou ningún ficheiro a medias.
data-impex-what-you-chose = O que escolliches
data-impex-is-notebook = { $name } é unha libreta enteira (ou tráea dentro). As libretas impórtanse como unha libreta nova; esta non se toca.
data-impex-only-loose = Aquí só se engaden páxinas soltas: ficheiros Markdown (.md), de texto (.txt), páxinas web (.html) ou táboas (.csv).
data-impex-default-name = ficheiros
data-impex-wrapper-title = Importado · { $name }
data-impex-writer-stopped = o proceso de escritura detívose
data-impex-no-notebook-made = Non se creou ningunha libreta.
data-impex-is-obsidian = Recoñecido como bóveda de Obsidian.
data-impex-import-approx = O que se importou de forma aproximada:
data-impex-per-teamspace = En libretas novas, unha por teamspace («{ $name }»), sen cifrar: podes cifralas en Axustes.
data-impex-new-notebook-plain = Na libreta nova «{ $name }», sen cifrar.
data-impex-import-done = Importación rematada
data-impex-import-cancelled = Importación cancelada
data-impex-no-page-made = Non se creou ningunha páxina.
data-impex-import-skipped = O que non se importou:
data-impex-import-failed = Non se puido importar
data-impex-search-here = Buscar aquí
data-impex-stage-checking-pw = Comprobando o contrasinal
data-impex-stage-prep-encrypt = Preparando o cifrado da libreta nova
data-impex-stage-reading = Descifrando e lendo a libreta
data-impex-stage-pages = Copiando páxinas
data-impex-stage-attachments = Copiando anexos
data-impex-old-wrong-pw = O contrasinal non é correcto. É o que usabas para abrir esta libreta no Folio anterior.
data-impex-old-kept = A libreta do Folio anterior segue onde estaba, sen cambios.
data-impex-old-new-encrypted = Na libreta nova «{ $name }», cifrada co mesmo contrasinal.
data-impex-old-dup-ids = { $count ->
        [one] { $count } bloque con identificador baleiro ou repetido recibiu un novo
       *[other] { $count } bloques con identificador baleiro ou repetido recibiron un novo
    }
data-impex-old-tree-unreadable = a orde das páxinas non se puido ler: van por orde de creación
data-impex-old-pages-failed = { $count ->
        [one] { $count } páxina danada chegou baleira
       *[other] { $count } páxinas danadas chegaron baleiras
    }
data-impex-old-att-missing = { $count ->
        [one] { $count } anexo citado en bloques que non estaba no cartafol
       *[other] { $count } anexos citados en bloques que non estaban no cartafol
    }
data-impex-old-att-failed = { $count ->
        [one] { $count } anexo que non se puido ler
       *[other] { $count } anexos que non se puideron ler
    }
data-impex-old-done = Libreta importada
data-impex-stage-preparing = Preparando
data-impex-old-brought = Trouxéronse: páxinas e subpáxinas coa súa orde, bloques, tarefas, a papeleira e os anexos.
data-impex-old-no-folder = Non se atopou o cartafol do Folio anterior neste equipo. Se o tes noutro sitio, escólleo con «Outro cartafol…».
data-impex-old-none = Non hai libretas do Folio anterior neste cartafol.
data-impex-old-encrypted = Cifrada
data-impex-old-changed = cambiada o { $day }/{ $month }/{ $year }
data-impex-old-format = formato antigo
data-impex-searched-in = Buscado en { $path }
data-impex-old-type-pw = Escribe o contrasinal co que abrías esta libreta no Folio anterior.
data-impex-old-checking = Comprobando o contrasinal… (pode tardar uns segundos)
data-impex-old-encrypt-new = Cifrar a libreta nova con este mesmo contrasinal
data-impex-old-not-encrypted = Esta libreta non estaba cifrada: non fai falta contrasinal. A libreta nova quedará sen cifrar (podes cifrala despois en Axustes).
data-impex-old-will-bring = Tráense: páxinas e subpáxinas coa súa orde, bloques, tarefas, a papeleira e os anexos.
data-impex-old-wont-bring = Aínda non se traen: comentarios, modelos, conversas con Quill, conexións de integracións nin o historial de versións.
data-impex-old-untouched = A libreta do Folio anterior non se modifica: segue onde está.
data-impex-scope-page = Esta páxina
data-impex-scope-tree = Esta páxina e as súas subpáxinas
data-impex-scope-all = Toda a libreta
data-impex-what-export = Que exportar
data-impex-format = Formato
data-impex-old-plain = Sen cifrar
data-impex-old-encrypt-new-detail = Recomendado. Se o quitas, a libreta nova quedará sen cifrar neste equipo.
data-impex-scope-page-detail = «{ $title }», sen as súas subpáxinas.
data-impex-scope-tree-detail = Un cartafol que reproduce a árbore de páxinas.
data-impex-scope-all-detail = Todas as páxinas de «{ $name }».
data-impex-zip = Comprimir nun ficheiro ZIP
data-impex-export-pw = Contrasinal da libreta
data-impex-warn-encrypted = Esta libreta está cifrada, pero o exportado NON o estará: calquera que teña os ficheiros poderá lelos.
data-impex-warn-plain = O exportado non está cifrado: calquera que teña os ficheiros poderá lelos.
data-impex-prev-folio = Folio anterior
data-impex-loose-pages = Páxinas soltas
data-impex-note-pages = Para traer unha libreta enteira (OneNote, Evernote, Notion, Obsidian, o Folio anterior…) créase unha libreta nova: usa «Importar unha libreta». Non se sobrescribe nada. Non se descarga nada de internet.
data-impex-cancelling = Cancelando…
data-impex-preparing = Preparando…
data-impex-loose-pages-detail = Ficheiros Markdown (.md), de texto (.txt), páxinas web (.html) ou táboas (.csv). Cada ficheiro pasa a ser unha páxina desta libreta.
data-impex-cancel-note-old = Podes cancelar: non quedará nada a medias. A libreta do Folio anterior non se modifica.
data-impex-cancel-note = Podes cancelar: non quedará nada a medias.
data-impex-ts-sections-new = Cada teamspace como unha sección da libreta nova
data-impex-ts-own = Cada teamspace na súa propia libreta
data-impex-section-new = Crearase unha libreta nova, «{ $title }», coas páxinas desta sección e todo o que teñen dentro: bloques, anexos e propiedades.
data-impex-section-warn-enc = A libreta nova créase sen cifrar: podes cifrala despois en Axustes. Se algo falla ou cancelas, esta libreta queda como estaba.
data-impex-section-warn-plain = A libreta nova créase sen cifrar (podes cifrala en Axustes). Se algo falla ou cancelas, esta libreta queda como estaba.
data-impex-process-stopped = o proceso detívose
data-impex-section-kept = Esta libreta queda como estaba; non se creou ningunha libreta.
data-impex-section-trashed = A sección está na papeleira desta libreta (30 días).
data-impex-section-trash-failed = A libreta nova está feita, pero a sección non se puido mandar á papeleira e segue aquí: { $error }
data-impex-section-done = Sección pasada a unha libreta nova
data-impex-cancelled = Cancelado
data-impex-exporting = Exportando…
data-impex-pick-notebook = Escolle a libreta que queres traer.
data-impex-unlock-title = Desbloquear «{ $name }»
data-impex-notion-title = Importar de Notion
data-impex-moving = Pasando a unha libreta nova…
data-impex-export-title = Exportar
data-impex-is-nb-title = Isto é unha libreta
data-impex-pages-title = Importar páxinas
data-impex-import-title-plain = Importar
data-impex-export-btn = Exportar…
data-impex-create-notebook = Crear unha libreta nova
data-impex-import-notebook = Importar unha libreta…
data-impex-pick-files = Escoller ficheiros…
data-impex-pick-folder = Escoller cartafol…
data-impex-other-folder = Outro cartafol…
data-impex-checking = Comprobando…
data-impex-open-notebook = Abrir libreta
data-impex-importing = Importando…
data-impex-old-to-new = Do Folio anterior a unha libreta nova.
data-impex-import-title = Importar «{ $name }»
data-impex-notion-sub = { $count ->
        [one] A exportación trae { $count } teamspace. Escolle cal importar e onde.
       *[other] A exportación trae { $count } teamspaces. Escolle cales importar e onde.
    }
data-impex-move = Pasar a unha libreta nova
data-impex-export-sub = { $formats }, no teu equipo.
data-impex-pages-sub = Engade páxinas soltas a «{ $name }».
data-impex-ts-sections-detail = O normal: todo xunto, Quill veo todo.
data-impex-ts-sections-here = Cada teamspace como unha sección desta libreta
data-impex-ts-own-detail = Separadas: contrasinal, bloqueo e memoria de Quill propios. Créanse sen cifrar.
data-impex-section-trash = Cando estea lista, a sección pasará á papeleira desta libreta, onde se pode recuperar durante 30 días.
data-impex-section-failed = Non se puido pasar a sección
data-impex-section-default = Sección
data-impex-zip-detail = Un só ficheiro, cómodo para gardar ou enviar.
data-impex-old-readonly = Folio só le estas libretas: quedan onde están, sen cambios. O que escollas cópiase a unha libreta nova.
data-impex-wait = Agarda a que remate de importar ou exportar.
data-impex-from-title = De onde vés?
data-impex-from-sub = O que traias vai a unha libreta nova.
data-impex-from-old = Tamén as libretas cifradas
data-impex-from-notion = Conectar ou un ZIP
data-impex-from-notion-web = O ZIP que exporta
data-impex-from-onenote = .one, .onepkg ou ZIP
data-impex-from-obsidian = O cartafol da bóveda
data-impex-from-others = Outros
data-impex-from-files = Ficheiros
data-impex-from-files-detail = Markdown, HTML, texto, CSV
data-impex-from-folder = Un cartafol
data-impex-from-folder-detail = Cos seus subcartafoles
data-impex-from-backup = Copia de Folio
data-impex-from-offline = Nada se descarga de internet.
data-impex-notion-zip-title = ZIP de Notion
data-impex-notion-step-1 = En Notion, abre Axustes › Xeral › «Exportar todo el contenido del espacio de trabajo».
data-impex-notion-step-3 = Notion mándache unha ligazón ao correo. Descarga o ZIP e escólleo aquí.
data-impex-onenote-step-1 = No navegador, abre OneNote para a web e as túas libretas.
data-impex-onenote-step-2 = Clic dereito nunha › «Exportar bloc de notas».
data-impex-onenote-step-3 = Escolle aquí o ZIP. Tamén valen .one e .onepkg.
data-impex-onenote-note = OneNote só o ofrece nas contas persoais de OneDrive.
data-impex-evernote-step-1 = En Evernote para ordenador, abre a lista de libretas.
data-impex-evernote-step-2 = Menú «…» dunha libreta › «Exportar libreta…» › ENEX.
data-impex-evernote-step-3 = Escolle aquí o ficheiro. Podes escoller varios.
data-impex-from-word = .docx, tamén de Google Docs
data-impex-from-keep = A descarga de Google Takeout
data-impex-from-trello = Taboleiros exportados (.json)
data-impex-word-step-1 = De Word, o documento tal cal (.docx). Un .doc antigo, gárdao antes como .docx.
data-impex-word-step-2 = De Google Docs: Ficheiro › Descargar › Microsoft Word (.docx).
data-impex-word-step-3 = Escolle aquí os documentos, ou un ZIP con varios.
data-impex-keep-step-1 = En takeout.google.com, deixa marcado só Keep e preme «Seguinte paso».
data-impex-keep-step-2 = Crea a exportación. Google avísate por correo cando está lista: descarga o ZIP.
data-impex-keep-step-3 = Escólleo aquí, sen descomprimir.
data-impex-trello-step-1 = En Trello, abre o taboleiro e o seu menú «…».
data-impex-trello-step-2 = «Imprimir, exportar e compartir» › exportar como JSON. Garda o ficheiro.
data-impex-trello-step-3 = Escólleo aquí: varios á vez, ou o ZIP dun espazo de traballo enteiro.
data-impex-obsidian-step-1 = A bóveda é un cartafol do teu equipo: o que ten dentro «.obsidian».
data-impex-obsidian-step-2 = Escóllea aquí.
data-impex-notion-how = Como o traemos?
data-impex-notion-connect = Conectar con Notion
data-impex-notion-connect-detail = Cos tipos de cada columna, as vistas e os comentarios. Usa internet.
data-impex-notion-more = Trae máis
data-impex-notion-zip = Un ZIP exportado
data-impex-notion-zip-detail = Sen internet. Conserva os espazos de equipo.
data-impex-note-new = Crearase unha libreta nova co importado, sen cifrar (podes cifrala despois en Axustes). Non se descarga nada de internet.
data-impex-is-notion = Recoñecido como exportación de Notion.
data-impex-notion-step-2 = Formato «HTML», que trae máis ca «Markdown y CSV» (tamén vale). Se sae «Incluir páginas privadas», actívao.
data-impex-notion-reads = Folio só le: non cambia nada alí.
data-impex-notion-token-1 = Abre a páxina de permisos de Notion.
data-impex-notion-token-2 = Preme «New token», ponlle un nome e escolle 7 días.
data-impex-notion-token-3 = «Create token», cópiao e pégao aquí.
data-impex-notion-open = Abrir Notion
data-impex-notion-paste = Pega o permiso
data-impex-notion-refused = Notion non o acepta. Cópiao enteiro ou crea outro.
data-impex-notion-expired = Notion xa non acepta o permiso. Crea outro para seguir.
data-impex-notion-offline = Non hai conexión con Notion.
data-impex-notion-disk = Non se puido gardar no disco: { $error }
data-impex-notion-said = Notion contestou cun erro ({ $error }).
data-impex-notion-nothing = Ese permiso non chega a ningunha páxina.
data-impex-notion-listing = { $count ->
        [one] { $count } páxina atopada…
       *[other] { $count } páxinas atopadas…
    }
data-impex-notion-keyring = Gárdase no chaveiro deste equipo e bórrase ao rematar.
data-impex-notion-memory = Este equipo non ten chaveiro: o permiso esquécese ao pechar Folio.
data-impex-notion-owner = Nos plans gratuíto e Business, de serie só o pode crear quen é propietario do espazo.
data-impex-notion-half = Quedou a medias. Co permiso, segue onde ía.
data-impex-notion-discard = Descartar o traído
data-impex-notion-pick = Que queres traer?
data-impex-notion-pick-sub = As páxinas de primeiro nivel, con todo o de dentro.
data-impex-notion-each = Cada unha chega como
data-impex-notion-as-section = Sección
data-impex-notion-as-page = Páxina
data-impex-notion-new = libreta nova
data-impex-notion-bring = Traer
data-impex-notion-bringing = Traendo de Notion
data-impex-notion-meanwhile = Podes pechar isto e seguir co teu.
data-impex-notion-making = Facendo a libreta…
data-impex-notion-of = { $done } de { $total } páxinas
data-impex-notion-left = { $count ->
        [one] queda arredor de { $count } min
       *[other] quedan uns { $count } min
    }
data-impex-notion-waiting = Sen conexión: segue ao volver.
data-impex-notion-stopping = Detendo…
data-impex-notion-stop = Deter
data-impex-notion-behind = Seguir en segundo plano
data-impex-notion-halted = A importación de Notion quedou a medias
data-impex-notion-ready = { $count ->
        [one] Notion: { $count } páxina nunha libreta nova
       *[other] Notion: { $count } páxinas nunha libreta nova
    }
data-impex-notion-see = Ver
data-impex-notion-not-forgotten = O permiso non se puido borrar do chaveiro: quítao en Notion.
data-impex-notion-revoke = Quitalo en Notion
data-impex-here = Xa está aquí
data-impex-here-of = O teu { $app } xa está aquí
data-impex-word-pages = { $count ->
        [one] páxina
       *[other] páxinas
    }
data-impex-word-databases = { $count ->
        [one] base de datos
       *[other] bases de datos
    }
data-impex-word-files = { $count ->
        [one] ficheiro
       *[other] ficheiros
    }
data-impex-changed = { $count ->
        [one] Unha cousa cambiou un pouco
       *[other] { $count } cousas cambiaron un pouco
    }
data-impex-left-out = { $count ->
        [one] Unha cousa quedou fóra
       *[other] { $count } cousas quedaron fóra
    }
data-impex-notion-cut = Quedou a medias
data-impex-notion-go-on = Seguir
data-impex-notion-halted-kept = O traído está gardado.
data-impex-notion-forgotten = Permiso borrado deste equipo
data-impex-of-pages = de { $total } páxinas
data-impex-of = de { $total }
