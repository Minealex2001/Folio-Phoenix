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
data-impex-n-onenote = { $count ->
        [one] OneNote-tik irakurrita: orri { $count }.
       *[other] OneNote-tik irakurrita: { $count } orri.
    }
data-impex-n-evernote = { $count ->
        [one] Evernote-tik irakurrita: ohar { $count }.
       *[other] Evernote-tik irakurrita: { $count } ohar.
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
data-impex-is-notion = Notion-en esportazio gisa ezagutu da (Markdown eta CSV).
data-impex-is-obsidian = Obsidian-en gordailu gisa ezagutu da.
data-impex-import-approx = Gutxi gorabehera inportatutakoa:
data-impex-per-teamspace = Koaderno berrietan, teamspace bakoitzeko bat («{ $name }»), enkriptatu gabe: Ezarpenak atalean enkripta ditzakezu.
data-impex-new-notebook-plain = «{ $name }» koaderno berrian, enkriptatu gabe: Ezarpenak atalean enkripta dezakezu.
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
data-impex-old-left-behind = Ekarri ez dena (bertsio honetan oraindik ez dago, edo falta zen):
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
data-impex-note-new = Koaderno berri bat sortuko da inportatutakoarekin, enkriptatu gabe (gero Ezarpenak atalean enkripta dezakezu). Ez da ezer internetetik deskargatzen.
data-impex-note-pages = Koaderno oso bat ekartzeko (OneNote, Evernote, Notion, Obsidian, aurreko Folio…), koaderno berri bat sortzen da: erabili «Inportatu koaderno bat». Ez da ezer gainidazten. Ez da ezer internetetik deskargatzen.
data-impex-cancelling = Bertan behera uzten…
data-impex-preparing = Prestatzen…
data-impex-progress-of = { $done }/{ $total }
data-impex-prev-folio-detail = Folioren aurreko bertsioko zure koadernoak, enkriptatuak ere bai. Koaderno berri batera kopiatzen dira; jatorrizkoak ez dira ukitzen.
data-impex-guided = Migrazio gidatua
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
data-impex-copy-approx = Gutxi gorabehera kopiatutakoa:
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
data-impex-bring-notes = Ekarri zure oharrak Foliora.
data-impex-ts-sections-detail = Ohikoena: dena elkarrekin, Quillek dena ikusten du.
data-impex-ts-sections-here = Teamspace bakoitza koaderno honen atal gisa
data-impex-ts-own-detail = Bereizita: pasahitza, blokeoa eta Quillen memoria beraienak. Enkriptatu gabe sortzen dira.
data-impex-section-trash = Prest dagoenean, atala koaderno honetako zakarrontzira pasako da, eta 30 egunez berreskura daiteke bertatik.
data-impex-copy-skipped = Kopiatu ez dena:
data-impex-section-failed = Ezin izan da atala eraman
data-impex-section-default = Atala
data-impex-zip-detail = Fitxategi bakar bat, gordetzeko edo bidaltzeko erosoa.
data-impex-old-readonly = Foliok koaderno hauek irakurri baino ez ditu egiten: dauden lekuan geratzen dira, aldaketarik gabe. Aukeratzen duzuna koaderno berri batera kopiatzen da.
data-impex-wait = Itxaron inportatzen edo esportatzen amaitu arte.
