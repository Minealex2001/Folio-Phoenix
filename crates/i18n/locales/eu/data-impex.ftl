# Importar y exportar: diálogos, progreso y resúmenes.

data-impex-n-pages = { $count ->
        [one] { $count } orri
       *[other] { $count } orri
    }
data-impex-n-blocks = { $count ->
        [one] { $count } bloke
       *[other] { $count } bloke
    }
data-impex-n-attachments = { $count ->
        [one] { $count } eranskin
       *[other] { $count } eranskin
    }
data-impex-n-databases = { $count ->
        [one] { $count } datu-base
       *[other] { $count } datu-base
    }
data-impex-n-canvases = { $count ->
        [one] { $count } oihal (.canvas), bakoitza bere orrian.
       *[other] { $count } oihal (.canvas), bakoitza bere orrian.
    }
data-impex-n-evernote = { $count ->
        [one] Evernote-tik irakurrita: ohar { $count }.
       *[other] Evernote-tik irakurrita: { $count } ohar.
    }
data-impex-n-keep = { $count ->
        [one] Google Keep-etik irakurrita: ohar { $count }.
       *[other] Google Keep-etik irakurrita: { $count } ohar.
    }
data-impex-n-trello = { $count ->
        [one] Trellotik irakurrita: arbela { $count }.
       *[other] Trellotik irakurrita: { $count } arbel.
    }
data-impex-n-sections = { $count ->
        [one] Atal berri { $count }.
       *[other] { $count } atal berri.
    }
data-impex-n-pages-bare = { $count ->
        [one] { $count } orri
       *[other] { $count } orri
    }
data-impex-spoken-list = { $rest } edo { $last }
data-impex-under-tenth = 0,1 s baino gutxiago
data-impex-old-pw-placeholder = Aurreko Folioren pasahitza
data-impex-export-here = Esportatu hona
data-impex-export-failed = Ezin izan da esportatu
data-impex-size-in-time = { $size } · { $time }
data-impex-export-approx = Gutxi gorabehera esportatutakoa:
data-impex-export-cancelled = Esportazioa bertan behera utzi da
data-impex-saved-to = Hemen gorde da: { $path }
data-impex-export-skipped = Esportatu ezin izan dena:
data-impex-export-done = Esportazioa amaitu da
data-impex-no-half-file = Ez da fitxategirik erdizka utzi.
data-impex-what-you-chose = Aukeratu duzuna
data-impex-is-notebook = { $name }: koaderno oso bat da (edo barruan dakar). Koadernoak koaderno berri gisa inportatzen dira; hau ez da ukitzen.
data-impex-only-loose = Hemen orri solteak baino ez dira gehitzen: Markdown fitxategiak (.md), testukoak (.txt), web-orriak (.html) edo taulak (.csv).
data-impex-default-name = fitxategiak
data-impex-wrapper-title = Inportatua · { $name }
data-impex-writer-stopped = idazketa-prozesua gelditu da
data-impex-no-notebook-made = Ez da koadernorik sortu.
data-impex-is-obsidian = Obsidian-en gordailu gisa ezagutu da.
data-impex-import-approx = Gutxi gorabehera inportatutakoa:
data-impex-per-teamspace = Koaderno berrietan, teamspace bakoitzeko bat («{ $name }»), enkriptatu gabe: Ezarpenak atalean enkripta ditzakezu.
data-impex-new-notebook-plain = «{ $name }» koaderno berrian, enkriptatu gabe.
data-impex-import-done = Inportazioa amaitu da
data-impex-import-cancelled = Inportazioa bertan behera utzi da
data-impex-no-page-made = Ez da orririk sortu.
data-impex-import-skipped = Inportatu ez dena:
data-impex-import-failed = Ezin izan da inportatu
data-impex-search-here = Bilatu hemen
data-impex-stage-checking-pw = Pasahitza egiaztatzen
data-impex-stage-prep-encrypt = Koaderno berriaren enkriptazioa prestatzen
data-impex-stage-reading = Koadernoa deszifratzen eta irakurtzen
data-impex-stage-pages = Orriak kopiatzen
data-impex-stage-attachments = Eranskinak kopiatzen
data-impex-old-wrong-pw = Pasahitza ez da zuzena. Aurreko Folion koaderno hau irekitzeko erabiltzen zenuena da.
data-impex-old-kept = Aurreko Folioren koadernoa lehengo lekuan dago, aldaketarik gabe.
data-impex-old-new-encrypted = «{ $name }» koaderno berrian, pasahitz berarekin enkriptatuta.
data-impex-old-dup-ids = { $count ->
        [one] Identifikatzaile hutsa edo errepikatua zuen bloke { $count } identifikatzaile berria jaso du
       *[other] Identifikatzaile hutsa edo errepikatua zuten { $count } blokek identifikatzaile berria jaso dute
    }
data-impex-old-tree-unreadable = orrien ordena ezin izan da irakurri: sorreraren ordenan doaz
data-impex-old-pages-failed = { $count ->
        [one] Hondatutako orri { $count } hutsik iritsi da
       *[other] Hondatutako { $count } orri hutsik iritsi dira
    }
data-impex-old-att-missing = { $count ->
        [one] Blokeetan aipatutako eranskin { $count } ez zegoen karpetan
       *[other] Blokeetan aipatutako { $count } eranskin ez zeuden karpetan
    }
data-impex-old-att-failed = { $count ->
        [one] Ezin izan da eranskin { $count } irakurri
       *[other] Ezin izan dira { $count } eranskin irakurri
    }
data-impex-old-done = Koadernoa inportatu da
data-impex-stage-preparing = Prestatzen
data-impex-old-brought = Ekarri dira: orriak eta azpiorriak beren ordenarekin, blokeak, zereginak, zakarrontzia eta eranskinak.
data-impex-old-no-folder = Ez da aurreko Folioren karpeta aurkitu ordenagailu honetan. Beste leku batean baduzu, aukeratu «Beste karpeta bat…» bidez.
data-impex-old-none = Karpeta honetan ez dago aurreko Folioren koadernorik.
data-impex-old-encrypted = Enkriptatuta
data-impex-old-changed = aldatua: { $year }/{ $month }/{ $day }
data-impex-old-format = formatu zaharra
data-impex-searched-in = Hemen bilatu da: { $path }
data-impex-old-type-pw = Idatzi aurreko Folion koaderno hau irekitzeko erabiltzen zenuen pasahitza.
data-impex-old-checking = Pasahitza egiaztatzen… (segundo batzuk behar izan ditzake)
data-impex-old-encrypt-new = Enkriptatu koaderno berria pasahitz berarekin
data-impex-old-not-encrypted = Koaderno hau ez zegoen enkriptatuta: ez da pasahitzik behar. Koaderno berria enkriptatu gabe geratuko da (gero Ezarpenak atalean enkripta dezakezu).
data-impex-old-will-bring = Ekartzen da: orriak eta azpiorriak beren ordenarekin, blokeak, zereginak, zakarrontzia eta eranskinak.
data-impex-old-wont-bring = Oraindik ez da ekartzen: iruzkinak, txantiloiak, Quillekin izandako elkarrizketak, integrazioen konexioak eta bertsioen historia.
data-impex-old-untouched = Aurreko Folioren koadernoa ez da aldatzen: lehengo lekuan geratzen da.
data-impex-scope-page = Orri hau
data-impex-scope-tree = Orri hau eta bere azpiorriak
data-impex-scope-all = Koaderno osoa
data-impex-what-export = Zer esportatu
data-impex-format = Formatua
data-impex-old-plain = Enkriptatu gabe
data-impex-old-encrypt-new-detail = Gomendatua. Kentzen baduzu, koaderno berria enkriptatu gabe geratuko da ordenagailu honetan.
data-impex-scope-page-detail = «{ $title }», azpiorririk gabe.
data-impex-scope-tree-detail = Orrien zuhaitza errepikatzen duen karpeta bat.
data-impex-scope-all-detail = «{ $name }» koadernoko orri guztiak.
data-impex-zip = Konprimatu ZIP fitxategi batean
data-impex-export-pw = Koadernoaren pasahitza
data-impex-warn-encrypted = Koaderno hau enkriptatuta dago, baina esportatutakoa EZ da egongo: fitxategiak dituen edonork irakurri ahal izango ditu.
data-impex-warn-plain = Esportatutakoa ez dago enkriptatuta: fitxategiak dituen edonork irakurri ahal izango ditu.
data-impex-prev-folio = Aurreko Folio
data-impex-loose-pages = Orri solteak
data-impex-note-pages = Koaderno oso bat ekartzeko (OneNote, Evernote, Notion, Obsidian, aurreko Folio…), koaderno berri bat sortzen da: erabili «Inportatu koaderno bat». Ez da ezer gainidazten. Ez da ezer internetetik deskargatzen.
data-impex-cancelling = Bertan behera uzten…
data-impex-preparing = Prestatzen…
data-impex-loose-pages-detail = Markdown fitxategiak (.md), testukoak (.txt), web-orriak (.html) edo taulak (.csv). Fitxategi bakoitza koaderno honetako orri bat bihurtzen da.
data-impex-cancel-note-old = Bertan behera utz dezakezu: ez da ezer erdizka geratuko. Aurreko Folioren koadernoa ez da aldatzen.
data-impex-cancel-note = Bertan behera utz dezakezu: ez da ezer erdizka geratuko.
data-impex-ts-sections-new = Teamspace bakoitza koaderno berriaren atal gisa
data-impex-ts-own = Teamspace bakoitza bere koadernoan
data-impex-section-new = «{ $title }» koaderno berria sortuko da atal honetako orriekin eta barruan duten guztiarekin: blokeak, eranskinak eta propietateak.
data-impex-section-warn-enc = Koaderno berria enkriptatu gabe sortzen da: gero Ezarpenak atalean enkripta dezakezu. Zerbaitek huts egiten badu edo bertan behera uzten baduzu, koaderno hau lehen bezala geratzen da.
data-impex-section-warn-plain = Koaderno berria enkriptatu gabe sortzen da (Ezarpenak atalean enkripta dezakezu). Zerbaitek huts egiten badu edo bertan behera uzten baduzu, koaderno hau lehen bezala geratzen da.
data-impex-process-stopped = prozesua gelditu da
data-impex-section-kept = Koaderno hau lehen bezala geratzen da; ez da koadernorik sortu.
data-impex-section-trashed = Atala koaderno honetako zakarrontzian dago (30 egun).
data-impex-section-trash-failed = Koaderno berria eginda dago, baina ezin izan da atala zakarrontzira bidali eta hemen jarraitzen du: { $error }
data-impex-section-done = Atala koaderno berri batera eraman da
data-impex-cancelled = Bertan behera utzita
data-impex-exporting = Esportatzen…
data-impex-pick-notebook = Aukeratu ekarri nahi duzun koadernoa.
data-impex-unlock-title = Desblokeatu «{ $name }»
data-impex-notion-title = Inportatu Notion-etik
data-impex-moving = Koaderno berri batera eramaten…
data-impex-export-title = Esportatu
data-impex-is-nb-title = Hau koaderno bat da
data-impex-pages-title = Inportatu orriak
data-impex-import-title-plain = Inportatu
data-impex-export-btn = Esportatu…
data-impex-create-notebook = Sortu koaderno berri bat
data-impex-import-notebook = Inportatu koaderno bat…
data-impex-pick-files = Aukeratu fitxategiak…
data-impex-pick-folder = Aukeratu karpeta…
data-impex-other-folder = Beste karpeta bat…
data-impex-checking = Egiaztatzen…
data-impex-open-notebook = Ireki koadernoa
data-impex-importing = Inportatzen…
data-impex-old-to-new = Aurreko Foliotik koaderno berri batera.
data-impex-import-title = Inportatu «{ $name }»
data-impex-notion-sub = { $count ->
        [one] Esportazioak teamspace { $count } dakar. Aukeratu zein inportatu eta nora.
       *[other] Esportazioak { $count } teamspace dakartza. Aukeratu zein inportatu eta nora.
    }
data-impex-move = Eraman koaderno berri batera
data-impex-export-sub = { $formats }, zure ordenagailuan.
data-impex-pages-sub = Gehitu orri solteak «{ $name }» koadernora.
data-impex-ts-sections-detail = Ohikoena: dena elkarrekin, Quillek dena ikusten du.
data-impex-ts-sections-here = Teamspace bakoitza koaderno honen atal gisa
data-impex-ts-own-detail = Bereizita: pasahitza, blokeoa eta Quillen memoria beraienak. Enkriptatu gabe sortzen dira.
data-impex-section-trash = Prest dagoenean, atala koaderno honetako zakarrontzira pasako da, eta 30 egunez berreskura daiteke bertatik.
data-impex-section-failed = Ezin izan da atala eraman
data-impex-section-default = Atala
data-impex-zip-detail = Fitxategi bakar bat, gordetzeko edo bidaltzeko erosoa.
data-impex-old-readonly = Foliok koaderno hauek irakurri baino ez ditu egiten: dauden lekuan geratzen dira, aldaketarik gabe. Aukeratzen duzuna koaderno berri batera kopiatzen da.
data-impex-wait = Itxaron inportatzen edo esportatzen amaitu arte.
data-impex-from-title = Nondik zatoz?
data-impex-from-sub = Ekartzen duzuna koaderno berri batera doa.
data-impex-from-old = Koaderno enkriptatuak ere bai
data-impex-from-notion = Konektatu edo ZIP bat
data-impex-from-notion-web = Esportatzen duen ZIPa
data-impex-from-onenote = .one, .onepkg edo ZIP
data-impex-from-obsidian = Biltegiaren karpeta
data-impex-from-others = Besteak
data-impex-from-files = Fitxategiak
data-impex-from-files-detail = Markdown, HTML, testua, CSV
data-impex-from-folder = Karpeta bat
data-impex-from-folder-detail = Bere azpikarpetekin
data-impex-from-backup = Folioren babeskopia
data-impex-from-offline = Ez da ezer deskargatzen internetetik.
data-impex-notion-zip-title = Notionen ZIPa
data-impex-notion-step-1 = Notionen, ireki Ezarpenak › Orokorra › «Exportar todo el contenido del espacio de trabajo».
data-impex-notion-step-3 = Notionek esteka bat bidaltzen dizu postaz. Deskargatu ZIPa eta aukeratu hemen.
data-impex-onenote-step-1 = Nabigatzailean, ireki webeko OneNote eta zure koadernoak.
data-impex-onenote-step-2 = Egin klik eskuineko botoiarekin batean › «Exportar bloc de notas».
data-impex-onenote-step-3 = Aukeratu hemen ZIPa. .one eta .onepkg ere balio dute.
data-impex-onenote-note = OneNotek OneDriveko kontu pertsonaletan bakarrik eskaintzen du.
data-impex-evernote-step-1 = Ordenagailurako Evernoten, ireki koadernoen zerrenda.
data-impex-evernote-step-2 = Koaderno baten «…» menua › «Exportar libreta…» › ENEX.
data-impex-evernote-step-3 = Aukeratu hemen fitxategia. Bat baino gehiago aukera ditzakezu.
data-impex-from-word = .docx, Google Docs-ekoak ere bai
data-impex-from-keep = Google Takeout-en deskarga
data-impex-from-trello = Esportatutako arbelak (.json)
data-impex-word-step-1 = Wordetik, dokumentua dagoen bezala (.docx). .doc zahar bat, gorde lehenago .docx gisa.
data-impex-word-step-2 = Google Docs-etik: Fitxategia › Deskargatu › Microsoft Word (.docx).
data-impex-word-step-3 = Aukeratu hemen dokumentuak, edo batzuk dituen ZIP bat.
data-impex-keep-step-1 = takeout.google.com helbidean, utzi Keep bakarrik markatuta eta sakatu «Hurrengo urratsa».
data-impex-keep-step-2 = Sortu esportazioa. Googlek posta bidez abisatuko dizu prest dagoenean: deskargatu ZIPa.
data-impex-keep-step-3 = Aukeratu hemen, deskonprimitu gabe.
data-impex-trello-step-1 = Trellon, ireki arbela eta bere «…» menua.
data-impex-trello-step-2 = «Inprimatu, esportatu eta partekatu» › esportatu JSON gisa. Gorde fitxategia.
data-impex-trello-step-3 = Aukeratu hemen: hainbat aldi berean, edo lan-eremu oso baten ZIPa.
data-impex-obsidian-step-1 = Biltegia zure ordenagailuko karpeta bat da: barruan «.obsidian» duena.
data-impex-obsidian-step-2 = Aukeratu hemen.
data-impex-notion-how = Nola ekarriko dugu?
data-impex-notion-connect = Konektatu Notionekin
data-impex-notion-connect-detail = Zutabe bakoitzaren mota, ikuspegiak eta iruzkinak barne. Internet erabiltzen du.
data-impex-notion-more = Gehiago dakar
data-impex-notion-zip = Esportatutako ZIP bat
data-impex-notion-zip-detail = Internetik gabe. Lantaldeen espazioak gordetzen ditu.
data-impex-note-new = Koaderno berri bat sortuko da inportatutakoarekin, enkriptatu gabe (gero Ezarpenak atalean enkripta dezakezu). Ez da ezer internetetik deskargatzen.
data-impex-is-notion = Notionen esportazio gisa ezagutua.
data-impex-notion-step-2 = «HTML» formatua, «Markdown y CSV» baino gehiago dakarrena (hori ere balio du). «Incluir páginas privadas» agertzen bada, aktibatu.
data-impex-notion-reads = Folio-k irakurri besterik ez du egiten: ez du ezer aldatzen han.
data-impex-notion-token-1 = Ireki Notion-en baimenen orria.
data-impex-notion-token-2 = Sakatu «New token», jarri izen bat eta aukeratu 7 egun.
data-impex-notion-token-3 = «Create token», kopiatu eta itsatsi hemen.
data-impex-notion-open = Ireki Notion
data-impex-notion-paste = Itsatsi baimena
data-impex-notion-refused = Notion-ek ez du onartzen. Kopiatu osorik edo sortu beste bat.
data-impex-notion-expired = Notion-ek ez du baimena onartzen dagoeneko. Sortu beste bat jarraitzeko.
data-impex-notion-offline = Ez dago Notion-ekin konexiorik.
data-impex-notion-disk = Ezin izan da diskoan gorde: { $error }
data-impex-notion-said = Notion-ek errore batekin erantzun du ({ $error }).
data-impex-notion-nothing = Baimen hori ez da inongo orritara iristen.
data-impex-notion-listing = { $count ->
        [one] Orri { $count } aurkitu da…
       *[other] { $count } orri aurkitu dira…
    }
data-impex-notion-keyring = Ordenagailu honetako giltzatakoan gordetzen da, eta amaitzean ezabatzen da.
data-impex-notion-memory = Ordenagailu honek ez du giltzatakorik: baimena ahaztu egiten da Folio ixtean.
data-impex-notion-owner = Doako eta Business planetan, berez espazioaren jabeak bakarrik sor dezake.
data-impex-notion-half = Erdizka geratu zen. Baimenarekin, zegoen lekutik jarraituko du.
data-impex-notion-discard = Baztertu ekarritakoa
data-impex-notion-pick = Zer ekarri nahi duzu?
data-impex-notion-pick-sub = Lehen mailako orriak, barruko guztiarekin.
data-impex-notion-each = Bakoitza honela iristen da
data-impex-notion-as-section = Atala
data-impex-notion-as-page = Orria
data-impex-notion-new = koaderno berria
data-impex-notion-bring = Ekarri
data-impex-notion-bringing = Notion-etik ekartzen
data-impex-notion-meanwhile = Hau itxi eta zurearekin jarraitu dezakezu.
data-impex-notion-making = Koadernoa egiten…
data-impex-notion-of = { $done } / { $total } orri
data-impex-notion-left = { $count ->
        [one] { $count } min inguru falta da
       *[other] { $count } min inguru falta dira
    }
data-impex-notion-waiting = Konexiorik gabe: itzultzean jarraituko du.
data-impex-notion-stopping = Gelditzen…
data-impex-notion-stop = Gelditu
data-impex-notion-behind = Jarraitu atzeko planoan
data-impex-notion-halted = Notion-eko inportazioa erdizka geratu da
data-impex-notion-ready = { $count ->
        [one] Notion: orri { $count } koaderno berri batean
       *[other] Notion: { $count } orri koaderno berri batean
    }
data-impex-notion-see = Ikusi
data-impex-notion-not-forgotten = Baimena ezin izan da giltzatakotik ezabatu: kendu Notion-en.
data-impex-notion-revoke = Kendu Notion-en
data-impex-here = Hemen dago
data-impex-here-of = Zure { $app } hemen dago
data-impex-word-pages = { $count ->
        [one] orri
       *[other] orri
    }
data-impex-word-databases = { $count ->
        [one] datu-base
       *[other] datu-base
    }
data-impex-word-files = { $count ->
        [one] fitxategi
       *[other] fitxategi
    }
data-impex-changed = { $count ->
        [one] Gauza bat pixka bat aldatu da
       *[other] { $count } gauza pixka bat aldatu dira
    }
data-impex-left-out = { $count ->
        [one] Gauza bat kanpoan geratu da
       *[other] { $count } gauza kanpoan geratu dira
    }
data-impex-notion-cut = Erdizka geratu da
data-impex-notion-go-on = Jarraitu
data-impex-notion-halted-kept = Ekarritakoa gordeta dago.
data-impex-notion-forgotten = Baimena ordenagailu honetatik ezabatuta
data-impex-of-pages = { $total } orritik
data-impex-of = { $total }(e)tik
