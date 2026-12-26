# Exportar (crates/interop): textos fijos de las exportaciones y avisos.

store-export-note-canvas-shapes = Oihalak .canvas formatuan: Folioren formak eta blokeak testu-txartel gisa doaz (orriak oihal osoa gordetzen du)
store-export-note-canvas-strokes = Oihalak .canvas formatuan: eskuzko trazuak ez dira sartzen JSON Canvas-en (orriak oihal osoa gordetzen du)
store-export-note-missing-attachments = Koadernoan falta diren eranskinak (helbidea uzten da)
store-export-note-big-images = 40 MiB baino handiagoak diren irudiak ez dira txertatu
store-export-note-unreadable-attachments = Irakurri ezin izan diren eranskinak
store-export-err-page-missing = orria ez dago edo zakarrontzian dago
store-export-stage-pages = Orriak esportatzen
store-export-stage-attachments = Eranskinak kopiatzen
store-export-kind-task-md = Zereginak: data, lehentasuna eta egoera testuan eta folio iruzkin batean
store-export-kind-kanban-md = Kanban arbelak: konfigurazioa folio iruzkin batean (txartelak zereginak dira)
store-export-kind-meeting-md = Bilerak: transkripzio irakurgarria + datu osoak folio iruzkin batean
store-export-kind-database-md = Datu-baseak: ikuspegi aktiboaren taula irakurgarria + datu osoak folio iruzkin batean
store-export-kind-database-other = Datu-baseak: ikuspegi aktiboaren taula (iragazkirik gabe; formulak eta rollup-ak kalkulatuta)
store-export-kind-canvas-md = Oihalak: .canvas fitxategi bat orriaren ondoan (JSON Canvas, Obsidian-en irekitzen da) eta datu osoak folio iruzkin batean
store-export-kind-toggle-md = Zabaltzekoak zerrenda gisa idatzita
store-export-kind-callout-md = Abisuak «> [!NOTE]» gisa idatzita
store-export-kind-kanban-other = Kanban arbelak ohar gisa erakutsita (txartelak zeregin gisa agertzen dira)
store-export-kind-meeting-other = Bilerak: laburpena eta transkripzioa testuan (audiorik gabe)
store-export-kind-media-pdf = Audioa eta bideoa: fitxategiaren izena soilik (eranskinak/ karpetan kopiatua)
store-export-kind-files-text = Irudiak eta fitxategiak: izena soilik
store-export-kind-toc-omitted = Aurkibideak eta orri-bideak kanpo utzi dira
store-export-task-due = epea: { $date }
store-export-task-priority = lehentasuna: { $level ->
        [low] baxua
        [medium] ertaina
        [high] altua
        [urgent] premiazkoa
       *[other] { $other }
    }
store-export-task-in-progress = martxan
store-export-task-untitled = Izenbururik gabeko zeregina
store-export-image-link = Irudia: { $address }
store-export-image-missing = Irudia ez dago erabilgarri: { $address }
store-export-drive-empty = Drive-ko fitxategiak: hutsik
store-export-drive-title = Drive-ko fitxategiak
store-export-template-button = txantiloi-botoia
store-export-kanban-note = Kanban arbela: bere txartelak orri honetako zereginak dira.
store-export-meeting = Bilera
store-export-meeting-titled = Bilera: { $title }
store-export-database = Datu-basea
store-export-kanban-md = Kanban arbela: txartelak orri honetako zereginak dira.
store-export-toc = Orriaren aurkibidea
store-export-breadcrumb = Orriaren bidea
store-export-block = «{ $kind }» blokea
store-export-embed-missing = Existitzen ez den orri txertatua: { $name }
store-export-embed-outside = Esportazio honetan ez dagoen orri txertatua
store-export-column = Zutabea: { $index }/{ $total }
store-export-pdf-font = ezin izan da letra-tipo bat irakurri
store-export-pdf-failed = ezin izan da PDFa sortu
store-export-file = Fitxategia: { $name }
store-export-empty = Hutsik
store-export-drive-unreadable = (blokearen datuak ezin dira irakurri)
store-export-canvas-summary = Oihala: { $summary }
store-export-canvas-unreadable = Oihala (ezin da irakurri)
store-export-template-label = Txantiloia
store-export-template-text = Txantiloiaren testua…
store-export-no-name = Izenik gabe

# Follow-up pass
store-export-err-create = ezin izan da { $path } sortu
store-export-notebook-name = Koadernoa
store-export-err-canvas-svg = Oihalaren SVGa
store-export-note-pdf-glyphs = PDF: letra-tipoetan glifo ez duten karaktereak (emojiak, CJK) kanpo utzi dira
