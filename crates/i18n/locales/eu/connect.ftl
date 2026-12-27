# Tareas de otros servicios y avisos a un canal (crates/connect)
connect-err-address = Helbide horrek ez du balio.
connect-err-key = Gakoak ez du balio edo ez du baimenik.
connect-err-gone = Ez dago, edo gako honek ezin du ikusi.
connect-err-busy = Eskaera gehiegi. Folio geroago saiatuko da berriro.
connect-err-no-way = Han ezin da egoera horretara pasa oraingo egoeratik.
connect-err-refused = Ez du onartu ({ $status } errorea).
connect-err-refused-why = Ez du onartu: { $why }
connect-err-network = Ez du erantzuten. Egiaztatu konexioa eta helbidea.
connect-err-odd = Foliok ulertzen ez duen zerbait erantzun du.
connect-state-open = Irekita
connect-state-closed = Itxita

connect-err-here = Ezin izan da koadernoan gorde.
connect-no-key = { $name } zerbitzuaren gakoa falta da ordenagailu honetan. Jarri Integrazioak atalean.
connect-synced =
    { $came ->
        [0] Egunean
        [one] Zeregin 1 iritsi da
       *[other] { $came } zeregin iritsi dira
    }{ $changed ->
        [0] { "" }
        [one] { " " }· aldaketa 1
       *[other] { " " }· { $changed } aldaketa
    }
connect-retry = Saiatu berriro
connect-done = Prest
connect-remove = Kendu

# Avisos: lo que llega al canal
connect-say-hello = Foliok hemen abisatuko du aukeratzen duzunaz.
connect-say-test = Folioren proba.
connect-say-due = Epemuga: { $title } ({ $page })
connect-say-new = Zeregin berria: { $title } ({ $page })
connect-say-done = Eginda: { $title } ({ $page })
connect-say-due-many = { $n } zeregin epemugan.
connect-say-new-many = { $n } zeregin berri.
connect-say-done-many = { $n } zeregin eginda.
connect-say-copy-failed = Babeskopia batek huts egin du.
connect-say-sync-failed = Sinkronizazioa gelditu egin da.

# Tablero
connect-menu = Ekarri zereginak hemendik…
connect-menu-linked = Zereginak: { $name }…
connect-pill-bad = arazoekin
connect-pill-tip = Sinkronizatu: { $name }
connect-ago-now = orain
connect-ago-min = duela { $n } min
connect-ago-hours = duela { $n } h
connect-card-pull = { $key } · pull request
connect-clash = Gatazkan
connect-clash-here = Hemen: { $text }
connect-clash-there = { $name }: { $text }
connect-clash-keep-here = Hemen
connect-clash-text = testu hau
connect-clash-other-text = beste testu bat

# Panel «Traer tareas de…»
connect-panel-title = Ekarri zereginak: { $name }
connect-panel-title-none = Ekarri zereginak
connect-panel-not-yours = Beste pertsona batek sinkronizatzen du.
connect-panel-connect-first = Konektatu lehenik Jira, GitHub, GitLab, Trello edo YouTrack.
connect-panel-connect = Konektatu
connect-panel-conn = Kontua
connect-panel-repo = Biltegia
connect-panel-project = Proiektua
connect-panel-board = Taula
connect-panel-choose = Aukeratu
connect-panel-search = Bilatu
connect-panel-asking = Galdetzen…
connect-panel-no-places = Gako honek ez du bat ere ikusten.
connect-panel-none-found = Emaitzarik ez
connect-panel-pulls = Ekarri pull request-ak ere
connect-panel-merges = Ekarri merge request-ak ere
connect-panel-columns = Zutabe bakoitza, { $name } zerbitzuan
connect-panel-nothing = Ezer ez
connect-panel-create = Sortu han txartel berriak
connect-panel-off = Utzi sinkronizatzeari
connect-panel-bring = Ekarri zereginak
connect-panel-bring-n =
    { $n ->
        [one] Ekarri zeregin 1
       *[other] Ekarri { $n } zeregin
    }
connect-state-label = «{ $name }» etiketa

# Ajustes › Integraciones
connect-tasks = Zereginak
connect-notices = Jakinarazpenak
connect-card-jira = Zure proiektuetako gorabeherak, hodeian edo zure zerbitzarian.
connect-card-github = Zure biltegietako issue-ak eta pull request-ak.
connect-card-gitlab = Issue-ak eta merge request-ak, baita zure zerbitzarian ere.
connect-card-trello = Zerrendak eta txartelak, beren azpizereginekin.
connect-card-youtrack = Zure proiektuetako gorabeherak.
connect-card-channel = Jakinarazpenak kanal batean.
connect-card-teams = Jakinarazpenak kanal batean, Workflows bidez.
connect-field-address-of = Helbidea: { $example }
connect-field-address-own = Helbidea, { $home } ez bada
connect-field-email = Posta (hutsik zure zerbitzaria bada)
connect-field-key = Gakoa
connect-field-token = Tokena
connect-field-webhook = Webhook-aren helbidea
connect-field-missing = Gakoa falta da.
connect-where-key = Sortu gakoa
connect-where-webhook = Nola sortzen den
connect-key-missing = Gakoa falta da ordenagailu honetan
connect-put-key = Jarri gakoa
connect-quit = { $name } kendu?
connect-quit-tasks-stay = Zereginak geratzen dira eta sinkronizatzeari uzten diote.

# Página de un canal
connect-chan-channel = Kanala
connect-chan-elsewhere = Beste ordenagailu batek abisatzen du
connect-chan-from-here = Abisatu honetatik
connect-chan-test = Bidali proba bat
connect-chan-sent = Bidalita
connect-chan-what = Zertaz abisatu
connect-chan-where = Nondik
connect-event-due = Zeregin baten epemuga
connect-event-new = Zeregin berria
connect-event-done = Zeregina eginda
connect-event-comment = Iruzkin berria
connect-event-trouble = Kopia batek edo sinkronizazioak huts egiten du
connect-scope = Orriak
connect-scope-all = Koaderno osoa
connect-scope-page = { $name } eta bere azpiorriak
connect-scope-gone = Jada ez dagoen orri bat

# Apps de este equipo que envían páginas
connect-apps = Ordenagailu honetako aplikazioak
connect-apps-allow = Utzi beste aplikazioei orriak bidaltzen
connect-apps-ask = Foliok lehen aldiz saiatzen denean galdetzen du.
connect-apps-revoke = Kendu baimena
connect-apps-sent =
    { $n ->
        [0] Orririk ez koaderno honetan
        [one] Orri 1 sortu du
       *[other] { $n } orri sortu ditu
    }
connect-app-notify = «{ $name }» aplikazioak orriak bidali nahi dizkio Foliori.
connect-app-send = «{ $name }» aplikazioari orriak bidaltzen utzi?
connect-app-send-note = Irekita dagoen koadernoan orriak sortu eta sortzen dituenak aldatu ahal izango ditu.
connect-app-change = «{ $name }» aplikazioari «{ $page }» aldatzen utzi?
connect-app-change-note = Aurretik bertsio bat gordetzen da historian.
connect-add-channel = Gehitu beste kanal bat
connect-say-comment = { $n ->
    [one] Iruzkin berria «{ $page }» orrian
   *[other] { $n } iruzkin berri «{ $page }» orrian
}
