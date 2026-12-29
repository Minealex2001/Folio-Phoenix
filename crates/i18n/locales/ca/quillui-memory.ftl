# Quill: interfaz.

quillui-memory-f-all = Tot
quillui-memory-f-chat = Xats
quillui-memory-f-page = Notes
quillui-memory-f-meeting = Reunions
quillui-memory-f-import = Importats
quillui-memory-f-manual = A mà
quillui-memory-f-pinned = Fixats
quillui-memory-o-chat = D'un xat
quillui-memory-o-page-named = De «{ $label }»
quillui-memory-o-page = D'una nota
quillui-memory-o-meeting = D'una reunió
quillui-memory-o-import-named = Importat de { $label }
quillui-memory-o-import = Importat d'una altra IA
quillui-memory-o-manual = Afegit a mà
quillui-memory-fake-provider = el proveïdor de prova
quillui-memory-learnt-extracted = Extret amb { $name }
quillui-memory-learnt = Après amb { $name }
quillui-memory-day-today = avui
quillui-memory-day-yesterday = ahir
quillui-memory-g-pinned = Fixats
quillui-memory-g-recent = Recents
quillui-memory-g-older = Anteriors
quillui-memory-err-no-notebook = no hi ha cap llibreta oberta
quillui-memory-err-timeout = la llibreta no ha respost a temps
quillui-memory-fail-edit = No s'ha pogut corregir el record.
quillui-memory-fail-pin = No s'ha pogut fixar el record.
quillui-memory-fail-delete = No s'ha pogut esborrar el record.
quillui-memory-fail-restore = No s'ha pogut recuperar el record.
quillui-memory-fail-add = No s'ha pogut afegir el record.
quillui-memory-fail-other = No s'ha pogut fer el canvi.
quillui-memory-learnt-bar = { $count ->
        [one] Quill ha après 1 cosa nova { $from }. Estan marcades com a noves.
       *[other] Quill ha après { $count } coses noves { $from }. Estan marcades com a noves.
    }
quillui-memory-from-chat = d'un xat
quillui-memory-from-page-named = de «{ $label }»
quillui-memory-from-page = d'una nota
quillui-memory-from-meeting = d'una reunió
quillui-memory-toast-edited = Record corregit. Quill ja fa servir la versió nova.
quillui-memory-toast-pinned = Fixat: Quill el tindrà sempre present.
quillui-memory-toast-unpinned = Ja no està fixat.
quillui-memory-toast-added = Record afegit. Quill ja el té en compte.
quillui-memory-toast-no-chat = Aquesta conversa ja no existeix.
quillui-memory-toast-no-meeting = Aquesta reunió ja no és a la llibreta.
quillui-memory-toast-learning-on = Quill aprèn: { $what }.
quillui-memory-toast-learning-off = Quill deixa d'aprendre: { $what }. El que ja sap es queda.
quillui-memory-what-chats = els xats
quillui-memory-what-pages = les notes
quillui-memory-what-meetings = les reunions
quillui-memory-crumb = Memòria
quillui-memory-title = Memòria de Quill
quillui-memory-intro = El que Quill sap de tu i de «{ $name }». Ho aprèn sol dels teus xats, notes i reunions. Aquí ho veus, ho corregeixes o ho esborres; si un record està malament, Quill deixa de fer-lo servir tan bon punt el canvies.
quillui-memory-empty-filter = No hi ha records a «{ $filter }».
quillui-memory-empty-search = Res de la memòria coincideix amb «{ $query }».
quillui-memory-empty-search-filter = Res de la memòria coincideix amb «{ $query }» amb aquest filtre.
quillui-memory-count = { $count ->
        [0] Memòria buida
        [one] 1 record
       *[other] { $count } records
    }
quillui-memory-learning = Quill està aprenent…
quillui-memory-paused-busy = Aprendre està en pausa: l'equip està ocupat amb un altre programa.
quillui-memory-results = { $count ->
        [one] 1 resultat
       *[other] { $count } resultats
    }
quillui-memory-add-title = Afegeix un record
quillui-memory-add-hint = Retorn desa · Esc cancel·la. Un fet per record, que s'entengui sol.
quillui-memory-edit-hint = Retorn desa · Esc cancel·la
quillui-memory-open-chat = Obre el xat «{ $label }»
quillui-memory-open-meeting = Obre la reunió «{ $label }»
quillui-memory-open-origin = Obre l'origen
quillui-memory-edited-by-you = corregit per tu
quillui-memory-new = Nou
quillui-memory-unpin = Deixa de fixar
quillui-memory-pin = Fixa: Quill el té sempre present
quillui-memory-correct = Corregeix
quillui-memory-ph-search = Busca a la memòria…
quillui-memory-ph-add = Alguna cosa que Quill hagi de saber de tu…
quillui-memory-ph-edit = El record corregit
quillui-memory-close-notice = Tanca l'avís
quillui-memory-show-more = Mostra'n més ({ $rest })
quillui-memory-clear-search = Esborra la cerca
quillui-memory-add-btn-tip = Afegeix un record a mà
quillui-memory-empty-chat = Parla amb Quill
quillui-memory-empty-add = Afegeix-ne un a mà
quillui-memory-empty-import = Importa d'una altra IA
quillui-memory-empty-title = Quill encara no recorda res d'aquesta llibreta
quillui-memory-empty-desc = Anirà aprenent sol dels teus xats, notes i reunions: qui porta què, què es va decidir, com t'agrada treballar. Tot apareixerà aquí amb el seu origen, perquè ho corregeixis o ho esborris.
quillui-memory-card-learns = Aprèn de
quillui-memory-card-learns-desc = Apaga una font i Quill deixa d'aprendre'n. El que ja sap es queda fins que ho esborris.
quillui-memory-learns-off = Quill està apagat o sense model: no aprèn res fins que el configuris.
quillui-memory-learns-no-model = No aprèn: falta un model. Pot ser d'aquest equip o del núvol.
quillui-memory-learns-needs-far = Aprèn amb un model del núvol o amb la teva clau.
quillui-memory-learn-with = Aprèn amb { $name }
quillui-memory-learn-trouble = Ara no pot aprendre: { $error } Ho tornarà a provar més tard.
quillui-memory-card-import = Importa d'una altra IA
quillui-memory-card-import-desc = Porta el que ChatGPT, Claude o Gemini recorden de tu. Veus la llista abans de desar res.
quillui-memory-card-stored = On es desa
quillui-memory-card-stored-desc = Dins de «{ $name }», xifrada amb ella. Una altra llibreta té la seva memòria i Quill no les barreja. Viatja amb les còpies de seguretat.
quillui-memory-card-uses = Com la fa servir
quillui-memory-card-uses-desc = Quill busca a la memòria igual que a les teves pàgines i la cita quan la fa servir. Els records fixats els té sempre presents. En un xat temporal no la fa servir ni l'amplia.
quillui-memory-settings-btn = Configuració de la memòria
quillui-memory-src-off-cloud = apagat: sortiria a { $provider }
quillui-memory-warn = Perquè Quill aprengui ({ $what }), n'enviarà el text a { $provider }. Surt de l'equip i el tracta aquest proveïdor. Amb un model en aquest equip no surt res.
quillui-memory-warn-send = Envia a { $provider }
quillui-memory-deleted = Record esborrat. Quill ja no el fa servir.
quillui-memory-options = Opcions de la memòria
quillui-memory-reach = Com escric a cada persona
quillui-memory-reach-desc = Es desa el primer cop que tries
quillui-memory-reach-forget = Oblida
