views-drive-add-files = Gehitu fitxategiak
views-drive-added-files = { $count ->
        [0] Karpeta gehituta
        [one] Fitxategia gehituta
       *[other] { $count } fitxategi gehituta
    }
views-drive-adding-n = { $count ->
        [one] Fitxategia gehitzen…
       *[other] { $count } fitxategi gehitzen…
    }
views-drive-all-files = Fitxategi guztiak
views-drive-asc = Gorantz
views-drive-clip-empty = Arbela hutsik dago
views-drive-clip-no-files = Arbelean ez dago fitxategirik ez irudirik
views-drive-color-blue = Urdina
views-drive-color-green = Berdea
views-drive-color-orange = Laranja
views-drive-color-pink = Arrosa
views-drive-color-red = Gorria
views-drive-color-teal = Turkesa
views-drive-color-violet = Bioleta
views-drive-color-yellow = Horia
views-drive-contains = { $files ->
        [one] { $files } fitxategi
       *[other] { $files } fitxategi
    } · { $folders ->
        [one] { $folders } karpeta
       *[other] { $folders } karpeta
    }
views-drive-copy-saved = Kopia gordeta: { $name }
views-drive-default = Lehenetsia
views-drive-del-n = Ezabatu { $count } elementu
views-drive-delete-ellipsis = Ezabatu
views-drive-delete-folder = Ezabatu karpeta
views-drive-deleted-many = { $count } elementu ezabatuta
views-drive-deleted-one = «{ $name }» ezabatuta
views-drive-desc = Beherantz
views-drive-drag-items = { $count } elementu
views-drive-empty-folder = Karpeta hau hutsik dago
views-drive-empty-folder-hint = Arrastatu fitxategiak hona, itsatsi { $key } erabiliz edo sakatu «Gehitu fitxategiak».
views-drive-empty-none = Oraindik ez dago fitxategirik
views-drive-empty-none-hint = Arrastatu fitxategiak zure ordenagailutik, itsatsi { $key } erabiliz edo sakatu «Gehitu fitxategiak». Karpetak bisualak baino ez dira.
views-drive-empty-search = Ez dago izen hori duen fitxategi edo karpetarik.
views-drive-err-add = Ezin izan da gehitu: { $error }
views-drive-err-not-in-notebook = ez da koadernoko fitxategi bat
views-drive-err-nothing-save = ez dago zer gorderik
views-drive-err-open = Ezin izan da fitxategia ireki: ez dago koadernoan
views-drive-err-paste = Ezin izan da irudia itsatsi
views-drive-err-read-files = Ezin izan dira koadernoko fitxategiak irakurri.
views-drive-err-save = Ezin izan da kopia gorde
views-drive-folder-color = Karpetaren kolorea
views-drive-folder-color-ellipsis = Karpetaren kolorea…
views-drive-folder-del-note = Bere fitxategiak errora pasatzen dira.
views-drive-from-notebook = Koadernotik
views-drive-awaited = «{ $name }» oraindik ez da ordenagailu honetara iritsi
views-drive-gone = «{ $name }» jada ez dago koadernoan
views-drive-hist-added = gehituak: { $names }
views-drive-hist-and-more = { $list } eta beste { $count }
views-drive-hist-before = Lehen: { $what }
views-drive-hist-before-empty = Lehen: hutsik
views-drive-hist-before-notdrive = Lehen: drive bat ez zen testua
views-drive-hist-gone-dirs = kendutako karpetak: { $names }
views-drive-hist-moved = { $count ->
        [one] { $count } karpetaz aldatua
       *[other] { $count } karpetaz aldatuak
    }
views-drive-hist-name-quoted = «{ $name }»
views-drive-hist-new-dirs = karpeta berriak: { $names }
views-drive-hist-removed = kenduak: { $names }
views-drive-hist-renamed = izena aldatuak: { $names }
views-drive-hist-view-changed = ikuspegia aldatu da
views-drive-imp-add-n = Gehitu { $count }
views-drive-imp-added = { $count ->
        [one] Fitxategia gehituta koadernotik
       *[other] { $count } fitxategi gehituta koadernotik
    }
views-drive-imp-none = Ez dago fitxategi gehiagorik koadernoan
views-drive-imp-none-hint = Zure orrietako fitxategi-, irudi-, audio- eta bideo-blokeak hemen agertzen dira.
views-drive-imp-pick = Aukeratu fitxategiak
views-drive-imp-searching = Koadernoan fitxategiak bilatzen…
views-drive-imp-select-all = Hautatu denak
views-drive-imp-subtitle = Zure orrietan dauden fitxategiak, berriro kopiatu gabe. Hona gehituko dira: «{ $place }».
views-drive-imp-title = Gehitu koadernotik
views-drive-imp-total = { $count ->
        [one] { $count } fitxategi
       *[other] { $count } fitxategi
    }
views-drive-imp-unselect-all = Kendu denak
views-drive-kind-folder = Karpeta
views-drive-loc-checking = Egiaztatzen…
views-drive-loc-file = Ordenagailuko fitxategia: { $path }
views-drive-loc-missing = Falta da: jada ez dago koadernoan
views-drive-loc-saved = Koadernoan gordeta
views-drive-loc-url = Web-helbidea: { $url }
views-drive-move-to = Mugitu hona…
views-drive-move-to-title = Mugitu hona
views-drive-moved-many = { $count } elementu mugituta: «{ $place }»
views-drive-moved-one = Hona mugituta: «{ $place }»
views-drive-new-folder = Karpeta berria
views-drive-no-date = Datarik gabe
views-drive-no-name = Izenik gabe
views-drive-no-notebook = Ez dago koadernorik irekita
views-drive-no-notebook-save = Ez dago koadernorik irekita fitxategiak gordetzeko
views-drive-nothing-to-save = Ez dago gordetzeko fitxategirik
views-drive-open-folder = Ireki karpeta
views-drive-open-system = Ireki sistemarekin
views-drive-origin-notebook = Koadernotik gehitua
views-drive-origin-uploaded = Igota
views-drive-originals-deleted = { $msg } · jatorrizkoak diskotik ezabatu dira
views-drive-pasted = { $count ->
        [one] Irudia itsatsita
       *[other] { $count } irudi itsatsita
    }
views-drive-pasted-name = Itsatsitako irudia { $stamp }.{ $ext }
views-drive-pasted-name-n = Itsatsitako irudia { $stamp } ({ $n }).{ $ext }
views-drive-prop-added = Gehitze-data
views-drive-prop-contains = Edukia
views-drive-prop-folder = Karpeta
views-drive-prop-inside = Honen barruan
views-drive-prop-location = Kokalekua
views-drive-prop-origin = Jatorria
views-drive-prop-size = Tamaina
views-drive-prop-type = Mota
views-drive-properties = Propietateak
views-drive-raw-copied = Testua kopiatuta
views-drive-raw-copy = Kopiatu testua
views-drive-raw-desc = Ez dute fitxategi-bloke baten formatua (beste bertsio batekoak izan daitezke edo hondatu egin dira). Bere horretan gordetzen dira eta ez dira hemendik aldatuko; kopiatu ditzakezu berreskuratzeko.
views-drive-raw-empty = (hutsik)
views-drive-raw-title = Bloke honen datuak ezin dira irakurri
views-drive-restored = Leheneratuta
views-drive-results = { $count ->
        [one] { $count } emaitza «{ $query }» bilaketan
       *[other] { $count } emaitza «{ $query }» bilaketan
    }
views-drive-row-lacks = Falta da
views-drive-row-missing = Ez da aurkitzen
views-drive-save-copies = Gorde kopiak…
views-drive-save-copy = Gorde kopia bat…
views-drive-save-here = Gorde hemen
views-drive-save-to-computer = Gorde ordenagailuan…
views-drive-saved-many = { $count } kopia gordeta hemen: «{ $place }»
views-drive-saved-one = Kopia gordeta hemen: «{ $place }»
views-drive-saved-partial = { $ok }/{ $total } kopia gordeta; { $failed } ez daude koadernoan
views-drive-search-ph = Bilatu fitxategiak…
views-drive-selected = { $count ->
        [one] 1 hautatuta
       *[other] { $count } hautatuta
    }
views-drive-set-delete-originals = Ezabatu jatorrizkoak igotzean
views-drive-set-delete-originals-desc = Zure ordenagailuko fitxategiak fitxategi-bloke batera gehitzean (botoiaz, arrastatuz edo itsatsiz), diskotik ezabatzen dira koadernoan gorde ondoren. Ez dira sistemaren zakarrontzitik pasatzen.
views-drive-set-title = Fitxategiak (Drive blokea)
views-drive-sort-added = Igotze-data
views-drive-sort-by = Ordenatu honen arabera
views-drive-sort-kind = Mota
views-drive-sort-name = Izena
views-drive-sort-size = Tamaina
views-drive-sub-both = { $files } fitx. · { $folders } karp.
views-drive-sub-empty = Hutsik
views-drive-sub-files = { $count ->
        [one] { $count } fitxategi
       *[other] { $count } fitxategi
    }
views-drive-sub-folders = { $count ->
        [one] { $count } karpeta
       *[other] { $count } karpeta
    }
views-drive-summary-title = Drive-ko fitxategiak
views-drive-title = Fitxategiak
views-drive-type-audio = Audioa
views-drive-type-file = Fitxategia
views-drive-type-image = Irudia
views-drive-type-video = Bideoa
views-drive-unknown = Ezezaguna
views-drive-view = Ikusi
views-drive-viewer-cant = Ezin da irudi hau erakutsi
views-drive-viewer-cant-desc = Ez dago koadernoan edo bere formatua ezin da marraztu.
views-drive-viewer-help-many = ← → irudiz aldatzeko · gurpila edo + − handitzeko · Esc ixteko
views-drive-viewer-help-one = Gurpila edo + − handitzeko · arrastatu mugitzeko · Esc ixteko
views-drive-viewer-pos = { $n }/{ $total }
