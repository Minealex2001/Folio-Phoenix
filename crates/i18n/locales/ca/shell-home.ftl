shell-home-tasks = { $count ->
        [one] { $count } tasca
       *[other] { $count } tasques
    }
shell-home-events = { $count ->
        [one] { $count } esdeveniment
       *[other] { $count } esdeveniments
    }
shell-home-more-tasks = { $count ->
        [one] més de { $count } tasca
       *[other] més de { $count } tasques
    }
shell-home-more-events = { $count ->
        [one] més de { $count } esdeveniment
       *[other] més de { $count } esdeveniments
    }
shell-home-all-done = Totes les tasques d'avui, fetes.
shell-home-nothing-left = No et queda res per a avui.
shell-home-nothing-today = No tens res per a avui.
shell-home-lead-fresh = Avui tens
shell-home-lead-one-left = Avui et queda
shell-home-lead-more-left = Avui et queden
shell-home-and = i
shell-home-all-done-one-left = Totes les tasques d'avui, fetes. Et queda
shell-home-all-done-more-left = Totes les tasques d'avui, fetes. Et queden
shell-home-image-open-failed = No s'ha pogut obrir la teva imatge d'Inici; torna a haver-hi el paisatge.
shell-home-image-use = Usa a Inici
shell-home-image-no-folder = Folio no té on desar la imatge.
shell-home-image-cannot-open = Folio no pot obrir aquesta imatge. Prova'n una altra: PNG, JPG, WebP, GIF o BMP, de fins a 64 MB.
shell-home-frame-hint = Arrossega la imatge amunt o avall
shell-home-customise = Personalitza
shell-home-image-stored = Folio en desa una còpia en aquest equip, sense xifrar i fora de les llibretes.
shell-home-image-copying = S'està copiant la imatge…
shell-home-image-change = Canvia…
shell-home-image-own = Usa una imatge teva…
shell-home-frame = Enquadra
shell-home-back-to-landscape = Torna al paisatge
shell-home-your-image = La teva imatge
shell-home-nothing-to-frame = És tan ampla que ja se'n veu tota l'alçada: no hi ha res a enquadrar.
shell-home-scene = Escena
shell-home-color = Color
shell-home-motion-still = Quiet: «Redueix el moviment» està activat a Configuració.
shell-home-motion-image = La imatge segueix una mica el ratolí.
shell-home-motion-landscape = El paisatge es mou a poc a poc i segueix una mica el ratolí.
shell-home-motion = Moviment
shell-home-new-event-placeholder = Esdeveniment nou… prova «sopar demà 21:00»
shell-home-new-task-placeholder = Tasca nova… prova «demà», p1, #etiqueta
shell-home-task-note = Tasca
shell-home-all-day = Tot el dia
shell-home-until = Fins a les { $time }
shell-home-join = Uneix-t'hi
shell-home-join-to = Uneix-te a { $name }
shell-home-prio-highest = Prioritat molt alta
shell-home-prio-high = Prioritat alta
shell-home-prio-medium = Prioritat mitjana
shell-home-prio-low = Prioritat baixa
shell-home-prio-lowest = Prioritat molt baixa
shell-home-task-hint = Retorn l'afegeix a «{ $inbox }» · Esc tanca · { $shortcut } obre Tasques
shell-home-event-hint = Retorn el crea al primer calendari (amb hora, o de tot el dia) · Esc tanca
shell-home-add-task = Afegeix una tasca
shell-home-open-calendar = Obre el calendari
shell-home-loading = S'està carregant el dia…
shell-home-create-event = Crea un esdeveniment
shell-home-nothing-today-block = No hi ha tasques ni esdeveniments per a avui.
shell-home-open-tasks = Tasques pendents
shell-home-view-open-tasks = { $count ->
        [one] Mostra la tasca pendent
       *[other] Mostra les { $count } tasques pendents
    }
shell-home-next-days = Propers dies
shell-home-notes-of = Notes del { $date }
shell-home-keep-writing = Continua escrivint
shell-home-view-recent = Mostra les recents
shell-home-no-notes-that-day = No es va editar cap nota aquell dia.
shell-home-no-notes-yet = Encara no has editat cap nota.
shell-home-legend-events = Esdeveniments
shell-home-legend-notes = Notes editades
shell-home-capture-note = Nota
shell-home-capture-event = Esdeveniment
shell-home-quick-capture = Captura ràpida
shell-home-empty-title = La llibreta és buida
shell-home-empty-detail = Crea la primera nota o afegeix una tasca amb la captura ràpida.
shell-home-create-note = Crea una nota
shell-home-part-calendar = Calendari
shell-home-part-favorites = Preferides
shell-home-part-roots = Pàgines principals
shell-home-part-search = Cerca
shell-home-part-clock = Rellotge
shell-home-part-notebook = Estat de la llibreta
shell-home-part-news = Novetats de la versió
shell-home-part-tip = Consell del dia
shell-home-part-up = Puja
shell-home-part-to-main = Passa a la columna principal
shell-home-part-to-side = Passa a la columna lateral
shell-home-part-remove = Treu
shell-home-arrange = Personalitza Inici
shell-home-arrange-reset = Com venia
shell-home-arrange-add = Afegeix
shell-home-arrange-all = Ja hi són tots.
shell-home-favorites-none = Afegeix-les des del menú de cada pàgina.
shell-home-search-notebook = Cerca a la llibreta
shell-home-notebook-pages = { $count ->
    [one] { $count } pàgina
   *[other] { $count } pàgines
}
shell-home-notebook-tasks = { $count ->
    [one] { $count } tasca oberta
   *[other] { $count } tasques obertes
}
shell-home-notebook-locked = Amb contrasenya
shell-home-notebook-plain = Sense contrasenya
shell-home-notebook-cloud = A Folio Cloud
shell-home-notebook-backup = Última còpia: { $when }
shell-home-news-title = Novetats de Folio { $version }
shell-home-news-1 = Plantilles i blocs sincronitzats.
shell-home-news-2 = Els PDF, els vídeos i l'àudio es veuen dins de la pàgina.
shell-home-news-3 = Més colors d'accent, el teu i un tema OLED.
shell-home-news-4 = Inici al teu gust.
shell-home-news-all = Totes les novetats
shell-home-tip-1 = Escriu «/» en una línia buida per veure tots els blocs.
shell-home-tip-2 = Escriu «@» per enllaçar una altra pàgina.
shell-home-tip-3 = [search] cerca des de qualsevol pantalla.
shell-home-tip-4 = «Trucar a l'Anna demà a les 10» crea la tasca amb la data i l'hora.
shell-home-tip-5 = Arrossega una pàgina de l'arbre al text i es queda com a enllaç.
shell-home-tip-6 = Obre Quill amb [quill] i pregunta-li per alguna cosa de la llibreta.
shell-home-tip-7 = Qualsevol pàgina es pot desar com a plantilla des del seu menú.
shell-home-tip-8 = Un bloc sincronitzat canvia alhora a totes les seves pàgines.
shell-home-tip-9 = L'historial de cada pàgina és al tauler dret.
shell-home-tip-10 = Selecciona text per veure la barra de format.
shell-home-tip-11 = [zen] deixa només el text a la pantalla.
shell-home-tip-12 = Les dreceres es canvien a Configuració › Dreceres.
shell-home-part-shortcuts = Accessos
shell-home-part-music = Música
shell-home-part-repeats = Es repeteix
shell-home-part-bookmarks = Adreces d'interès
shell-home-part-databases = Bases de dades
shell-home-part-activity = Activitat
shell-home-go-graph = Graf
shell-home-go-templates = Plantilles
shell-home-go-folder = Carpeta
shell-home-go-import = Importa
shell-home-go-sync = Sincronitza
shell-home-go-lock = Bloca
shell-home-go-settings = Configuració
shell-home-quill-tasks = Per quina tasca començo?
shell-home-quill-week = Resumeix la meva setmana
shell-home-quill-notes = Què vaig deixar a mitges?
shell-home-quill-open = Una altra pregunta
shell-home-music-open = Tria música
shell-home-music-connect = Connecta Spotify
shell-home-cloud-why = Les teves llibretes a tots els teus equips, xifrades.
shell-home-cloud-in = Entra
shell-home-cloud-here = Aquesta llibreta només és aquí
shell-home-cloud-conflict = Dos canvis alhora
shell-home-cloud-open = Compte
shell-home-repeats-none = Cap tasca no es repeteix.
shell-home-bookmarks-none = Encara no hi ha adreces d'interès.
shell-home-databases-none = Encara no hi ha bases de dades.
shell-home-activity-none = Encara no ha passat res.
shell-home-did-edit = Editada
shell-home-did-create = Creada
shell-home-did-trash = A la paperera
shell-home-did-task = Tasca feta
shell-home-columns = Columnes
shell-home-columns-auto = Automàtic
shell-home-columns-one = Una
shell-home-columns-two = Dues
shell-home-clock-twelve = 12 hores
shell-home-clock-seconds = Segons
shell-home-clock-zone = Zona horària
shell-home-clock-am = a. m.
shell-home-clock-pm = p. m.
shell-home-database-rows = { $count ->
        [one] { $count } fila
       *[other] { $count } files
    }
shell-home-part-links = Connexions
shell-home-part-weather = El temps
shell-home-links-connect = Connecta Jira, GitHub…
shell-home-notebook-folders = { $count ->
    [one] { $count } carpeta
   *[other] { $count } carpetes
}
shell-home-notebook-done = { $count ->
    [one] { $count } tasca feta
   *[other] { $count } tasques fetes
}
