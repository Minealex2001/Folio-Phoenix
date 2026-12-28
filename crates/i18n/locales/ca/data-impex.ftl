# Importar y exportar: diálogos, progreso y resúmenes.

data-impex-n-pages = { $count ->
        [one] { $count } pàgina
       *[other] { $count } pàgines
    }
data-impex-n-blocks = { $count ->
        [one] { $count } bloc
       *[other] { $count } blocs
    }
data-impex-n-attachments = { $count ->
        [one] { $count } adjunt
       *[other] { $count } adjunts
    }
data-impex-n-databases = { $count ->
        [one] { $count } base de dades
       *[other] { $count } bases de dades
    }
data-impex-n-canvases = { $count ->
        [one] { $count } llenç (.canvas), cadascun a la seva pàgina.
       *[other] { $count } llenços (.canvas), cadascun a la seva pàgina.
    }
data-impex-n-onenote = { $count ->
        [one] Llegit de OneNote: { $count } pàgina.
       *[other] Llegit de OneNote: { $count } pàgines.
    }
data-impex-n-evernote = { $count ->
        [one] Llegit d'Evernote: { $count } nota.
       *[other] Llegit d'Evernote: { $count } notes.
    }
data-impex-n-sections = { $count ->
        [one] { $count } secció nova.
       *[other] { $count } seccions noves.
    }
data-impex-n-pages-bare = { $count ->
        [one] { $count } pàgina
       *[other] { $count } pàgines
    }
data-impex-spoken-list = { $rest } o { $last }
data-impex-under-tenth = menys de 0,1 s
data-impex-old-pw-placeholder = Contrasenya del Folio anterior
data-impex-export-here = Exporta aquí
data-impex-export-failed = No s'ha pogut exportar
data-impex-size-in-time = { $size } en { $time }
data-impex-export-approx = El que s'ha exportat de manera aproximada:
data-impex-export-cancelled = Exportació cancel·lada
data-impex-saved-to = Desat a { $path }
data-impex-export-skipped = El que no s'ha pogut exportar:
data-impex-export-done = Exportació acabada
data-impex-no-half-file = No s'ha deixat cap fitxer a mitges.
data-impex-what-you-chose = El que has triat
data-impex-is-notebook = { $name } és una llibreta sencera (o la porta a dins). Les llibretes s'importen com a llibreta nova; aquesta no es toca.
data-impex-only-loose = Aquí només s'afegeixen pàgines soltes: fitxers Markdown (.md), de text (.txt), pàgines web (.html) o taules (.csv).
data-impex-default-name = fitxers
data-impex-wrapper-title = Importat · { $name }
data-impex-writer-stopped = el procés d'escriptura s'ha aturat
data-impex-no-notebook-made = No s'ha creat cap llibreta.
data-impex-is-notion = Reconegut com a exportació de Notion (Markdown i CSV).
data-impex-is-obsidian = Reconegut com a volta d'Obsidian.
data-impex-import-approx = El que s'ha importat de manera aproximada:
data-impex-per-teamspace = En llibretes noves, una per teamspace («{ $name }»), sense xifrar: les pots xifrar a Configuració.
data-impex-new-notebook-plain = A la llibreta nova «{ $name }», sense xifrar: la pots xifrar a Configuració.
data-impex-import-done = Importació acabada
data-impex-import-cancelled = Importació cancel·lada
data-impex-no-page-made = No s'ha creat cap pàgina.
data-impex-import-skipped = El que no s'ha importat:
data-impex-import-failed = No s'ha pogut importar
data-impex-search-here = Busca aquí
data-impex-stage-checking-pw = Comprovant la contrasenya
data-impex-stage-prep-encrypt = Preparant el xifratge de la llibreta nova
data-impex-stage-reading = Desxifrant i llegint la llibreta
data-impex-stage-pages = Copiant pàgines
data-impex-stage-attachments = Copiant adjunts
data-impex-old-wrong-pw = La contrasenya no és correcta. És la que feies servir per obrir aquesta llibreta al Folio anterior.
data-impex-old-kept = La llibreta del Folio anterior continua on era, sense canvis.
data-impex-old-new-encrypted = A la llibreta nova «{ $name }», xifrada amb la mateixa contrasenya.
data-impex-old-dup-ids = { $count ->
        [one] { $count } bloc amb identificador buit o repetit n'ha rebut un de nou
       *[other] { $count } blocs amb identificador buit o repetit n'han rebut un de nou
    }
data-impex-old-tree-unreadable = l'ordre de les pàgines no s'ha pogut llegir: van per ordre de creació
data-impex-old-pages-failed = { $count ->
        [one] { $count } pàgina malmesa ha arribat buida
       *[other] { $count } pàgines malmeses han arribat buides
    }
data-impex-old-att-missing = { $count ->
        [one] { $count } adjunt citat en blocs que no era a la carpeta
       *[other] { $count } adjunts citats en blocs que no eren a la carpeta
    }
data-impex-old-att-failed = { $count ->
        [one] { $count } adjunt que no s'ha pogut llegir
       *[other] { $count } adjunts que no s'han pogut llegir
    }
data-impex-old-left-behind = El que no s'ha portat (encara no existeix en aquesta versió, o faltava):
data-impex-old-done = Llibreta importada
data-impex-stage-preparing = Preparant
data-impex-old-brought = S'ha portat: pàgines i subpàgines amb el seu ordre, blocs, tasques, la paperera i els adjunts.
data-impex-old-no-folder = No s'ha trobat la carpeta del Folio anterior en aquest equip. Si la tens en un altre lloc, tria-la amb «Una altra carpeta…».
data-impex-old-none = No hi ha llibretes del Folio anterior en aquesta carpeta.
data-impex-old-encrypted = Xifrada
data-impex-old-changed = canviada el { $day }/{ $month }/{ $year }
data-impex-old-format = format antic
data-impex-searched-in = Buscat a { $path }
data-impex-old-type-pw = Escriu la contrasenya amb què obries aquesta llibreta al Folio anterior.
data-impex-old-checking = Comprovant la contrasenya… (pot trigar uns segons)
data-impex-old-encrypt-new = Xifra la llibreta nova amb aquesta mateixa contrasenya
data-impex-old-not-encrypted = Aquesta llibreta no estava xifrada: no cal contrasenya. La llibreta nova quedarà sense xifrar (la pots xifrar després a Configuració).
data-impex-old-will-bring = Es porta: pàgines i subpàgines amb el seu ordre, blocs, tasques, la paperera i els adjunts.
data-impex-old-wont-bring = Encara no es porten: comentaris, plantilles, converses amb Quill, connexions d'integracions ni l'historial de versions.
data-impex-old-untouched = La llibreta del Folio anterior no es modifica: continua on és.
data-impex-scope-page = Aquesta pàgina
data-impex-scope-tree = Aquesta pàgina i les subpàgines
data-impex-scope-all = Tota la llibreta
data-impex-what-export = Què s'exporta
data-impex-format = Format
data-impex-old-plain = Sense xifrar
data-impex-old-encrypt-new-detail = Recomanat. Si ho treus, la llibreta nova quedarà sense xifrar en aquest equip.
data-impex-scope-page-detail = «{ $title }», sense les subpàgines.
data-impex-scope-tree-detail = Una carpeta que reprodueix l'arbre de pàgines.
data-impex-scope-all-detail = Totes les pàgines de «{ $name }».
data-impex-zip = Comprimeix en un fitxer ZIP
data-impex-export-pw = Contrasenya de la llibreta
data-impex-warn-encrypted = Aquesta llibreta està xifrada, però el que s'exporti NO ho estarà: qualsevol que tingui els fitxers els podrà llegir.
data-impex-warn-plain = El que s'exporta no està xifrat: qualsevol que tingui els fitxers els podrà llegir.
data-impex-prev-folio = Folio anterior
data-impex-loose-pages = Pàgines soltes
data-impex-note-new = Es crearà una llibreta nova amb el que s'importi, sense xifrar (la pots xifrar després a Configuració). No es baixa res d'internet.
data-impex-note-pages = Per portar una llibreta sencera (OneNote, Evernote, Notion, Obsidian, el Folio anterior…) es crea una llibreta nova: fes servir «Importa una llibreta». No se sobreescriu res. No es baixa res d'internet.
data-impex-cancelling = Cancel·lant…
data-impex-preparing = Preparant…
data-impex-progress-of = { $done } de { $total }
data-impex-prev-folio-detail = Les teves llibretes de la versió anterior de Folio, també les xifrades. Es copien a una llibreta nova; les originals no es toquen.
data-impex-guided = Migració guiada
data-impex-loose-pages-detail = Fitxers Markdown (.md), de text (.txt), pàgines web (.html) o taules (.csv). Cada fitxer passa a ser una pàgina d'aquesta llibreta.
data-impex-cancel-note-old = Pots cancel·lar: no quedarà res a mitges. La llibreta del Folio anterior no es modifica.
data-impex-cancel-note = Pots cancel·lar: no quedarà res a mitges.
data-impex-ts-sections-new = Cada teamspace com una secció de la llibreta nova
data-impex-ts-own = Cada teamspace a la seva llibreta
data-impex-section-new = Es crearà una llibreta nova, «{ $title }», amb les pàgines d'aquesta secció i tot el que tenen a dins: blocs, adjunts i propietats.
data-impex-section-warn-enc = La llibreta nova es crea sense xifrar: la pots xifrar després a Configuració. Si alguna cosa falla o cancel·les, aquesta llibreta es queda com estava.
data-impex-section-warn-plain = La llibreta nova es crea sense xifrar (la pots xifrar a Configuració). Si alguna cosa falla o cancel·les, aquesta llibreta es queda com estava.
data-impex-process-stopped = el procés s'ha aturat
data-impex-section-kept = Aquesta llibreta es queda com estava; no s'ha creat cap llibreta.
data-impex-section-trashed = La secció és a la paperera d'aquesta llibreta (30 dies).
data-impex-section-trash-failed = La llibreta nova està feta, però la secció no s'ha pogut enviar a la paperera i continua aquí: { $error }
data-impex-copy-approx = El que s'ha copiat de manera aproximada:
data-impex-section-done = Secció passada a una llibreta nova
data-impex-cancelled = Cancel·lat
data-impex-exporting = Exportant…
data-impex-pick-notebook = Tria la llibreta que vols portar.
data-impex-unlock-title = Desbloqueja «{ $name }»
data-impex-notion-title = Importa de Notion
data-impex-moving = Passant a una llibreta nova…
data-impex-export-title = Exporta
data-impex-is-nb-title = Això és una llibreta
data-impex-pages-title = Importa pàgines
data-impex-import-title-plain = Importa
data-impex-export-btn = Exporta…
data-impex-create-notebook = Crea una llibreta nova
data-impex-import-notebook = Importa una llibreta…
data-impex-pick-files = Tria fitxers…
data-impex-pick-folder = Tria una carpeta…
data-impex-other-folder = Una altra carpeta…
data-impex-checking = Comprovant…
data-impex-open-notebook = Obre la llibreta
data-impex-importing = Important…
data-impex-old-to-new = Del Folio anterior a una llibreta nova.
data-impex-import-title = Importa «{ $name }»
data-impex-notion-sub = { $count ->
        [one] L'exportació porta { $count } teamspace. Tria quin importes i on.
       *[other] L'exportació porta { $count } teamspaces. Tria quins importes i on.
    }
data-impex-move = Passa a una llibreta nova
data-impex-export-sub = { $formats }, al teu equip.
data-impex-pages-sub = Afegeix pàgines soltes a «{ $name }».
data-impex-bring-notes = Porta les teves notes a Folio.
data-impex-ts-sections-detail = El més habitual: tot junt, Quill ho veu tot.
data-impex-ts-sections-here = Cada teamspace com una secció d'aquesta llibreta
data-impex-ts-own-detail = Separades: contrasenya, bloqueig i memòria de Quill propis. Es creen sense xifrar.
data-impex-section-trash = Quan estigui a punt, la secció passarà a la paperera d'aquesta llibreta, on es pot recuperar durant 30 dies.
data-impex-copy-skipped = El que no s'ha copiat:
data-impex-section-failed = No s'ha pogut passar la secció
data-impex-section-default = Secció
data-impex-zip-detail = Un sol fitxer, còmode per desar o enviar.
data-impex-old-readonly = Folio només llegeix aquestes llibretes: es queden on són, sense canvis. El que triïs es copia a una llibreta nova.
data-impex-wait = Espera que acabi d'importar o exportar.
