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
data-impex-n-evernote = { $count ->
        [one] Llegit d'Evernote: { $count } nota.
       *[other] Llegit d'Evernote: { $count } notes.
    }
data-impex-n-keep = { $count ->
        [one] Llegit de Google Keep: { $count } nota.
       *[other] Llegit de Google Keep: { $count } notes.
    }
data-impex-n-trello = { $count ->
        [one] Llegit de Trello: { $count } tauler.
       *[other] Llegit de Trello: { $count } taulers.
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
data-impex-is-obsidian = Reconegut com a volta d'Obsidian.
data-impex-import-approx = El que s'ha importat de manera aproximada:
data-impex-per-teamspace = En llibretes noves, una per teamspace («{ $name }»), sense xifrar: les pots xifrar a Configuració.
data-impex-new-notebook-plain = A la llibreta nova «{ $name }», sense xifrar.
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
data-impex-note-pages = Per portar una llibreta sencera (OneNote, Evernote, Notion, Obsidian, el Folio anterior…) es crea una llibreta nova: fes servir «Importa una llibreta». No se sobreescriu res. No es baixa res d'internet.
data-impex-cancelling = Cancel·lant…
data-impex-preparing = Preparant…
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
data-impex-ts-sections-detail = El més habitual: tot junt, Quill ho veu tot.
data-impex-ts-sections-here = Cada teamspace com una secció d'aquesta llibreta
data-impex-ts-own-detail = Separades: contrasenya, bloqueig i memòria de Quill propis. Es creen sense xifrar.
data-impex-section-trash = Quan estigui a punt, la secció passarà a la paperera d'aquesta llibreta, on es pot recuperar durant 30 dies.
data-impex-section-failed = No s'ha pogut passar la secció
data-impex-section-default = Secció
data-impex-zip-detail = Un sol fitxer, còmode per desar o enviar.
data-impex-old-readonly = Folio només llegeix aquestes llibretes: es queden on són, sense canvis. El que triïs es copia a una llibreta nova.
data-impex-wait = Espera que acabi d'importar o exportar.
data-impex-from-title = D'on vens?
data-impex-from-sub = El que portis va a una llibreta nova.
data-impex-from-old = També les llibretes xifrades
data-impex-from-notion = Connectar o un ZIP
data-impex-from-notion-web = El ZIP que exporta
data-impex-from-onenote = .one, .onepkg o ZIP
data-impex-from-obsidian = La carpeta de la volta
data-impex-from-others = Altres
data-impex-from-files = Fitxers
data-impex-from-files-detail = Markdown, HTML, text, CSV
data-impex-from-folder = Una carpeta
data-impex-from-folder-detail = Amb les subcarpetes
data-impex-from-backup = Còpia de Folio
data-impex-from-offline = No es descarrega res d'internet.
data-impex-notion-zip-title = ZIP de Notion
data-impex-notion-step-1 = A Notion, obre Configuració › General › «Exportar todo el contenido del espacio de trabajo».
data-impex-notion-step-3 = Notion t'envia un enllaç per correu. Descarrega el ZIP i tria'l aquí.
data-impex-onenote-step-1 = Al navegador, obre OneNote per al web i les teves llibretes.
data-impex-onenote-step-2 = Clic dret en una › «Exportar bloc de notas».
data-impex-onenote-step-3 = Tria aquí el ZIP. També valen .one i .onepkg.
data-impex-onenote-note = OneNote només ho ofereix als comptes personals de OneDrive.
data-impex-evernote-step-1 = A l'Evernote d'escriptori, obre la llista de llibretes.
data-impex-evernote-step-2 = Menú «…» d'una llibreta › «Exportar libreta…» › ENEX.
data-impex-evernote-step-3 = Tria aquí el fitxer. En pots triar més d'un.
data-impex-from-word = .docx, també de Google Docs
data-impex-from-keep = La baixada de Google Takeout
data-impex-from-trello = Taulers exportats (.json)
data-impex-word-step-1 = De Word, el document tal com és (.docx). Un .doc antic, desa’l abans com a .docx.
data-impex-word-step-2 = De Google Docs: Fitxer › Baixa › Microsoft Word (.docx).
data-impex-word-step-3 = Tria aquí els documents, o un ZIP amb més d’un.
data-impex-keep-step-1 = A takeout.google.com, deixa marcat només Keep i prem «Pas següent».
data-impex-keep-step-2 = Crea l’exportació. Google t’avisa per correu quan està a punt: baixa el ZIP.
data-impex-keep-step-3 = Tria’l aquí, sense descomprimir.
data-impex-trello-step-1 = A Trello, obre el tauler i el seu menú «…».
data-impex-trello-step-2 = «Imprimir, exportar i compartir» › exportar com a JSON. Desa el fitxer.
data-impex-trello-step-3 = Tria’l aquí: més d’un alhora, o el ZIP d’un espai de treball sencer.
data-impex-obsidian-step-1 = La volta és una carpeta del teu equip: la que té a dins «.obsidian».
data-impex-obsidian-step-2 = Tria-la aquí.
data-impex-notion-how = Com ho portem?
data-impex-notion-connect = Connectar amb Notion
data-impex-notion-connect-detail = Amb els tipus de cada columna, les vistes i els comentaris. Fa servir internet.
data-impex-notion-more = Porta més
data-impex-notion-zip = Un ZIP exportat
data-impex-notion-zip-detail = Sense internet. Conserva els espais d'equip.
data-impex-note-new = Es crearà una llibreta nova amb el que s'importi, sense xifrar (la pots xifrar després a Configuració). No es baixa res d'internet.
data-impex-is-notion = Reconegut com a exportació de Notion.
data-impex-notion-step-2 = Format «HTML», que porta més que «Markdown y CSV» (també val). Si surt «Incluir páginas privadas», activa-ho.
data-impex-notion-reads = Folio només llegeix: no hi canvia res.
data-impex-notion-token-1 = Obre la pàgina de permisos de Notion.
data-impex-notion-token-2 = Prem «New token», posa-li un nom i tria 7 dies.
data-impex-notion-token-3 = «Create token», copia’l i enganxa’l aquí.
data-impex-notion-open = Obre Notion
data-impex-notion-paste = Enganxa el permís
data-impex-notion-refused = Notion no l’accepta. Copia’l sencer o crea’n un altre.
data-impex-notion-expired = Notion ja no accepta el permís. Crea’n un altre per continuar.
data-impex-notion-offline = No hi ha connexió amb Notion.
data-impex-notion-disk = No s’ha pogut desar al disc: { $error }
data-impex-notion-said = Notion ha contestat amb un error ({ $error }).
data-impex-notion-nothing = Aquest permís no arriba a cap pàgina.
data-impex-notion-listing = { $count ->
        [one] { $count } pàgina trobada…
       *[other] { $count } pàgines trobades…
    }
data-impex-notion-keyring = Es desa al clauer d’aquest equip i s’esborra en acabar.
data-impex-notion-memory = Aquest equip no té clauer: el permís s’oblida en tancar Folio.
data-impex-notion-owner = Als plans gratuït i Business, per defecte només el pot crear qui és propietari de l’espai.
data-impex-notion-half = Va quedar a mitges. Amb el permís, continua on era.
data-impex-notion-discard = Descarta el que s’ha portat
data-impex-notion-pick = Què vols portar?
data-impex-notion-pick-sub = Les pàgines de primer nivell, amb tot el que hi ha dins.
data-impex-notion-each = Cadascuna arriba com a
data-impex-notion-as-section = Secció
data-impex-notion-as-page = Pàgina
data-impex-notion-new = llibreta nova
data-impex-notion-bring = Porta
data-impex-notion-bringing = Portant de Notion
data-impex-notion-meanwhile = Pots tancar això i continuar amb el teu.
data-impex-notion-making = Fent la llibreta…
data-impex-notion-of = { $done } de { $total } pàgines
data-impex-notion-left = { $count ->
        [one] queda aproximadament { $count } min
       *[other] queden uns { $count } min
    }
data-impex-notion-waiting = Sense connexió: continua quan torni.
data-impex-notion-stopping = Aturant…
data-impex-notion-stop = Atura
data-impex-notion-behind = Continua en segon pla
data-impex-notion-halted = La importació de Notion va quedar a mitges
data-impex-notion-ready = { $count ->
        [one] Notion: { $count } pàgina en una llibreta nova
       *[other] Notion: { $count } pàgines en una llibreta nova
    }
data-impex-notion-see = Mostra
data-impex-notion-not-forgotten = El permís no s’ha pogut esborrar del clauer: treu-lo a Notion.
data-impex-notion-revoke = Treu-lo a Notion
data-impex-here = Ja és aquí
data-impex-here-of = El teu { $app } ja és aquí
data-impex-word-pages = { $count ->
        [one] pàgina
       *[other] pàgines
    }
data-impex-word-databases = { $count ->
        [one] base de dades
       *[other] bases de dades
    }
data-impex-word-files = { $count ->
        [one] fitxer
       *[other] fitxers
    }
data-impex-changed = { $count ->
        [one] Una cosa ha canviat una mica
       *[other] { $count } coses han canviat una mica
    }
data-impex-left-out = { $count ->
        [one] Una cosa s’ha quedat fora
       *[other] { $count } coses s’han quedat fora
    }
data-impex-notion-cut = S’ha quedat a mitges
data-impex-notion-go-on = Continua
data-impex-notion-halted-kept = El que s’ha portat està desat.
data-impex-notion-forgotten = Permís esborrat d’aquest equip
data-impex-of-pages = de { $total } pàgines
data-impex-of = de { $total }
