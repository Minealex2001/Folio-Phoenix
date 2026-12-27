# Tareas de otros servicios y avisos a un canal (crates/connect)
connect-err-address = Aquesta adreça no val.
connect-err-key = La clau no val o no té permís.
connect-err-gone = No hi és, o aquesta clau no ho pot veure.
connect-err-busy = Massa peticions. Folio ho torna a provar més tard.
connect-err-no-way = Allà no es pot passar a aquest estat des del que té.
connect-err-refused = No ho ha acceptat (error { $status }).
connect-err-refused-why = No ho ha acceptat: { $why }
connect-err-network = No contesta. Comprova la connexió i l'adreça.
connect-err-odd = Ha contestat una cosa que Folio no entén.
connect-state-open = Oberta
connect-state-closed = Tancada

connect-err-here = No s'ha pogut desar a la llibreta.
connect-no-key = Falta la clau de { $name } en aquest equip. Posa-la a Integracions.
connect-synced =
    { $came ->
        [0] Al dia
        [one] Ha arribat 1 tasca
       *[other] Han arribat { $came } tasques
    }{ $changed ->
        [0] { "" }
        [one] { " " }· 1 canvi
       *[other] { " " }· { $changed } canvis
    }
connect-retry = Torna-ho a provar
connect-done = Fet
connect-remove = Treu

# Avisos: lo que llega al canal
connect-say-hello = Folio avisarà aquí del que triïs.
connect-say-test = Prova de Folio.
connect-say-due = Venç: { $title } ({ $page })
connect-say-new = Tasca nova: { $title } ({ $page })
connect-say-done = Feta: { $title } ({ $page })
connect-say-due-many = Vencen { $n } tasques.
connect-say-new-many = { $n } tasques noves.
connect-say-done-many = { $n } tasques fetes.
connect-say-copy-failed = Ha fallat una còpia de seguretat.
connect-say-sync-failed = La sincronització s'ha aturat.

# Tablero
connect-menu = Porta tasques de…
connect-menu-linked = Tasques de { $name }…
connect-pill-bad = amb problemes
connect-pill-tip = Sincronitza amb { $name }
connect-ago-now = ara
connect-ago-min = fa { $n } min
connect-ago-hours = fa { $n } h
connect-card-pull = { $key } · pull request
connect-clash = En conflicte
connect-clash-here = Aquí: { $text }
connect-clash-there = A { $name }: { $text }
connect-clash-keep-here = Aquí
connect-clash-text = aquest text
connect-clash-other-text = un altre text

# Panel «Traer tareas de…»
connect-panel-title = Porta tasques de { $name }
connect-panel-title-none = Porta tasques
connect-panel-not-yours = Ho sincronitza una altra persona.
connect-panel-connect-first = Connecta abans Jira, GitHub, GitLab, Trello o YouTrack.
connect-panel-connect = Connecta
connect-panel-conn = Compte
connect-panel-repo = Repositori
connect-panel-project = Projecte
connect-panel-board = Tauler
connect-panel-choose = Tria
connect-panel-search = Busca
connect-panel-asking = Preguntant…
connect-panel-no-places = Aquesta clau no en veu cap.
connect-panel-none-found = Sense resultats
connect-panel-pulls = Porta també pull requests
connect-panel-merges = Porta també merge requests
connect-panel-columns = Cada columna, a { $name }
connect-panel-nothing = Res
connect-panel-create = Crea-hi les targetes noves
connect-panel-off = Deixa de sincronitzar
connect-panel-bring = Porta tasques
connect-panel-bring-n =
    { $n ->
        [one] Porta 1 tasca
       *[other] Porta { $n } tasques
    }
connect-state-label = Etiqueta «{ $name }»

# Ajustes › Integraciones
connect-tasks = Tasques
connect-notices = Avisos
connect-card-jira = Incidències dels teus projectes, al núvol o al teu servidor.
connect-card-github = Issues i pull requests dels teus repositoris.
connect-card-gitlab = Issues i merge requests, també al teu servidor.
connect-card-trello = Llistes i targetes, amb les subtasques.
connect-card-youtrack = Incidències dels teus projectes.
connect-card-channel = Avisos en un canal.
connect-card-teams = Avisos en un canal, amb Workflows.
connect-field-address-of = Adreça: { $example }
connect-field-address-own = Adreça, si no és { $home }
connect-field-email = Correu (buit si és el teu servidor)
connect-field-key = Clau
connect-field-token = Token
connect-field-webhook = Adreça del webhook
connect-field-missing = Falta la clau.
connect-where-key = Crea la clau
connect-where-webhook = Com es crea
connect-key-missing = Falta la clau en aquest equip
connect-put-key = Posa la clau
connect-quit = Vols treure { $name }?
connect-quit-tasks-stay = Les tasques es queden i deixen de sincronitzar-se.

# Página de un canal
connect-chan-channel = Canal
connect-chan-elsewhere = Avisa un altre equip
connect-chan-from-here = Avisa des d'aquest
connect-chan-test = Envia una prova
connect-chan-sent = Enviat
connect-chan-what = Què s'avisa
connect-chan-where = D'on
connect-event-due = Una tasca venç
connect-event-new = Tasca nova
connect-event-done = Tasca feta
connect-event-comment = Comentari nou
connect-event-trouble = Falla una còpia o la sincronització
connect-scope = Pàgines
connect-scope-all = Tota la llibreta
connect-scope-page = { $name } i les subpàgines
connect-scope-gone = Una pàgina que ja no hi és

# Apps de este equipo que envían páginas
connect-apps = Apps d'aquest equip
connect-apps-allow = Deixa que altres apps enviïn pàgines
connect-apps-ask = Folio ho pregunta la primera vegada que una ho intenta.
connect-apps-revoke = Treu el permís
connect-apps-sent =
    { $n ->
        [0] Sense pàgines en aquesta llibreta
        [one] Ha creat 1 pàgina
       *[other] Ha creat { $n } pàgines
    }
connect-app-notify = «{ $name }» vol enviar pàgines a Folio.
connect-app-send = Vols deixar que «{ $name }» enviï pàgines?
connect-app-send-note = Podrà crear pàgines a la llibreta oberta i canviar les que creï.
connect-app-change = Vols deixar que «{ $name }» canviï «{ $page }»?
connect-app-change-note = Abans es desa una versió a l'historial.
connect-add-channel = Afegeix un altre canal
connect-say-comment = { $n ->
    [one] Comentari nou a «{ $page }»
   *[other] { $n } comentaris nous a «{ $page }»
}
