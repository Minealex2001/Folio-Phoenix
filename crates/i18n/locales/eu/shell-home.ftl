shell-home-tasks = { $count ->
        [one] zeregin { $count }
       *[other] { $count } zeregin
    }
shell-home-events = { $count ->
        [one] gertaera { $count }
       *[other] { $count } gertaera
    }
shell-home-more-tasks = { $count ->
        [one] { $count } zeregin baino gehiago
       *[other] { $count } zeregin baino gehiago
    }
shell-home-more-events = { $count ->
        [one] { $count } gertaera baino gehiago
       *[other] { $count } gertaera baino gehiago
    }
shell-home-all-done = Gaurko zeregin guztiak eginda.
shell-home-nothing-left = Ez zaizu ezer geratzen gaurko.
shell-home-nothing-today = Ez duzu ezer gaurko.
shell-home-lead-fresh = Gaur dituzu:
shell-home-lead-one-left = Gaur geratzen zaizu:
shell-home-lead-more-left = Gaur geratzen zaizkizu:
shell-home-and = eta
shell-home-all-done-one-left = Gaurko zeregin guztiak eginda. Geratzen zaizu:
shell-home-all-done-more-left = Gaurko zeregin guztiak eginda. Geratzen zaizkizu:
shell-home-image-open-failed = Ezin izan da zure Hasierako irudia ireki; paisaia itzuli da.
shell-home-image-use = Hasieran erabili
shell-home-image-no-folder = Foliok ez du irudia non gorde.
shell-home-image-cannot-open = Foliok ezin du irudi hori ireki. Probatu beste batekin: PNG, JPG, WebP, GIF edo BMP, 64 MB artekoa.
shell-home-frame-hint = Arrastatu irudia gora edo behera
shell-home-customise = Pertsonalizatu
shell-home-image-stored = Foliok kopia bat gordetzen du ordenagailu honetan, enkriptatu gabe eta zure koadernoetatik kanpo.
shell-home-image-copying = Irudia kopiatzen…
shell-home-image-change = Aldatu…
shell-home-image-own = Zure irudi bat erabili…
shell-home-frame = Enkoadratu
shell-home-back-to-landscape = Paisaiara itzuli
shell-home-your-image = Zure irudia
shell-home-nothing-to-frame = Hain da zabala, non altuera osoa ikusten den jada: ez dago enkoadratzeko ezer.
shell-home-scene = Eszena
shell-home-color = Kolorea
shell-home-motion-still = Geldi: «Mugimendua murriztu» aktibatuta dago Ezarpenetan.
shell-home-motion-image = Irudiak sagua pixka bat jarraitzen du.
shell-home-motion-landscape = Paisaia poliki mugitzen da eta sagua pixka bat jarraitzen du.
shell-home-motion = Mugimendua
shell-home-new-event-placeholder = Gertaera berria… probatu «afaria bihar 21:00»
shell-home-new-task-placeholder = Zeregin berria… probatu «bihar», p1, #etiketa
shell-home-task-note = Zeregina
shell-home-all-day = Egun osoa
shell-home-until = { $time } arte
shell-home-join = Batu
shell-home-join-to = Batu: { $name }
shell-home-prio-highest = Lehentasun oso handia
shell-home-prio-high = Lehentasun handia
shell-home-prio-medium = Lehentasun ertaina
shell-home-prio-low = Lehentasun txikia
shell-home-prio-lowest = Lehentasun oso txikia
shell-home-task-hint = Enter sakatuta «{ $inbox }» orrira gehitzen da · Esc itxi · { $shortcut } Zereginak ireki
shell-home-event-hint = Enter sakatuta zure lehen egutegian sortzen da (orduarekin edo egun osokoa) · Esc itxi
shell-home-add-task = Zeregina gehitu
shell-home-open-calendar = Egutegia ireki
shell-home-loading = Zure eguna kargatzen…
shell-home-create-event = Gertaera bat sortu
shell-home-nothing-today-block = Ez dago zereginik ez gertaerarik gaurko.
shell-home-open-tasks = Egiteke dauden zereginak
shell-home-view-open-tasks = { $count ->
        [one] Ikusi egiteke dagoen zeregina
       *[other] Ikusi egiteke dauden { $count } zereginak
    }
shell-home-next-days = Hurrengo egunak
shell-home-notes-of = Oharrak: { $date }
shell-home-keep-writing = Idazten jarraitu
shell-home-view-recent = Azkenak ikusi
shell-home-no-notes-that-day = Egun horretan ez da oharrik editatu.
shell-home-no-notes-yet = Oraindik ez duzu oharrik editatu.
shell-home-legend-events = Gertaerak
shell-home-legend-notes = Editatutako oharrak
shell-home-capture-note = Oharra
shell-home-capture-event = Gertaera
shell-home-quick-capture = Kaptura azkarra
shell-home-empty-title = Zure koadernoa hutsik dago
shell-home-empty-detail = Sortu zure lehen oharra edo gehitu zeregin bat kaptura azkarrarekin.
shell-home-create-note = Ohar bat sortu
shell-home-part-calendar = Egutegia
shell-home-part-favorites = Gogokoak
shell-home-part-roots = Orri nagusiak
shell-home-part-search = Bilatu
shell-home-part-clock = Erlojua
shell-home-part-notebook = Koadernoaren egoera
shell-home-part-news = Bertsioaren berritasunak
shell-home-part-tip = Eguneko aholkua
shell-home-part-up = Igo
shell-home-part-to-main = Eraman zutabe nagusira
shell-home-part-to-side = Eraman alboko zutabera
shell-home-part-remove = Kendu
shell-home-arrange = Pertsonalizatu Hasiera
shell-home-arrange-reset = Jatorrizkoa
shell-home-arrange-add = Gehitu
shell-home-arrange-all = Denak daude jada.
shell-home-favorites-none = Gehitu orri bakoitzaren menutik.
shell-home-search-notebook = Bilatu koadernoan
shell-home-notebook-pages = { $count ->
    [one] orri { $count }
   *[other] { $count } orri
}
shell-home-notebook-tasks = { $count ->
    [one] zeregin ireki { $count }
   *[other] { $count } zeregin ireki
}
shell-home-notebook-locked = Pasahitzarekin
shell-home-notebook-plain = Pasahitzik gabe
shell-home-notebook-cloud = Folio Cloud-en
shell-home-notebook-backup = Azken kopia: { $when }
shell-home-news-title = Folio { $version } bertsioaren berritasunak
shell-home-news-1 = Txantiloiak eta bloke sinkronizatuak.
shell-home-news-2 = PDFak, bideoak eta audioa orriaren barruan ikusten dira.
shell-home-news-3 = Azentu-kolore gehiago, zurea eta OLED gaia.
shell-home-news-4 = Hasiera zure gustura.
shell-home-news-all = Berritasun guztiak
shell-home-tip-1 = Idatzi «/» lerro huts batean bloke guztiak ikusteko.
shell-home-tip-2 = Idatzi «@» beste orri bat estekatzeko.
shell-home-tip-3 = [search] sakatuta, edozein pantailatatik bilatu.
shell-home-tip-4 = «Deitu Aneri bihar 10:00etan» zeregina sortzen du data eta orduarekin.
shell-home-tip-5 = Arrastatu zuhaitzeko orri bat testura eta esteka gisa geratzen da.
shell-home-tip-6 = Ireki Quill ([quill]) eta galdetu zure koadernoko zerbaiti buruz.
shell-home-tip-7 = Edozein orri txantiloi gisa gorde daiteke bere menutik.
shell-home-tip-8 = Bloke sinkronizatu bat aldi berean aldatzen da orri guztietan.
shell-home-tip-9 = Orri bakoitzaren historia eskuineko panelean dago.
shell-home-tip-10 = Hautatu testua formatu-barra ikusteko.
shell-home-tip-11 = [zen] sakatuta, testua bakarrik geratzen da pantailan.
shell-home-tip-12 = Lasterbideak hemen aldatzen dira: Ezarpenak › Lasterbideak.
shell-home-part-shortcuts = Lasterbideak
shell-home-part-music = Musika
shell-home-part-repeats = Errepikatzen da
shell-home-part-bookmarks = Laster-markak
shell-home-part-databases = Datu-baseak
shell-home-part-activity = Jarduera
shell-home-go-graph = Grafoa
shell-home-go-templates = Txantiloiak
shell-home-go-folder = Karpeta
shell-home-go-import = Inportatu
shell-home-go-sync = Sinkronizatu
shell-home-go-lock = Blokeatu
shell-home-go-settings = Ezarpenak
shell-home-quill-tasks = Zein zereginekin hasi?
shell-home-quill-week = Laburtu nire astea
shell-home-quill-notes = Zer utzi nuen erdizka?
shell-home-quill-open = Beste galdera bat
shell-home-music-open = Aukeratu musika
shell-home-music-connect = Konektatu Spotify
shell-home-cloud-why = Zure koadernoak zure gailu guztietan, zifratuta.
shell-home-cloud-in = Sartu
shell-home-cloud-here = Koaderno hau hemen bakarrik dago
shell-home-cloud-conflict = Bi aldaketa aldi berean
shell-home-cloud-open = Kontua
shell-home-repeats-none = Ez da zereginik errepikatzen.
shell-home-bookmarks-none = Oraindik ez dago laster-markarik.
shell-home-databases-none = Oraindik ez dago datu-baserik.
shell-home-activity-none = Oraindik ez da ezer gertatu.
shell-home-did-edit = Editatuta
shell-home-did-create = Sortuta
shell-home-did-trash = Zakarrontzira
shell-home-did-task = Zeregina eginda
shell-home-columns = Zutabeak
shell-home-columns-auto = Automatikoa
shell-home-columns-one = Bat
shell-home-columns-two = Bi
shell-home-clock-twelve = 12 ordu
shell-home-clock-seconds = Segundoak
shell-home-clock-zone = Ordu-eremua
shell-home-clock-am = a.m.
shell-home-clock-pm = p.m.
shell-home-database-rows = { $count ->
        [one] { $count } errenkada
       *[other] { $count } errenkada
    }
shell-home-part-links = Konexioak
shell-home-part-weather = Eguraldia
shell-home-links-connect = Konektatu Jira, GitHub…
shell-home-notebook-folders = { $count ->
    [one] { $count } karpeta
   *[other] { $count } karpeta
}
shell-home-notebook-done = { $count ->
    [one] { $count } zeregin eginda
   *[other] { $count } zeregin eginda
}
