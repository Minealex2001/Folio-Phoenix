# Copias de seguridad: Ajustes, restaurar, papelera de libretas.

data-backup-every-integer = Idatzi zenbaki oso bat.
data-backup-every-range = 5 minutu eta 30 egun artean.
data-backup-datetime = { $month } { $day }, { $year }, { $time }
data-backup-size-bytes = { $count } byte
data-backup-restored-name = { $name } (leheneratua: { $date })
data-backup-what-notebook = koadernoa
data-backup-after-meeting = Kopia bilera amaitzean egingo da.
data-backup-no-documents-choose = Ez da ordenagailu honetako Dokumentuak karpeta aurkitzen. Aukeratu karpeta bat kopietarako.
data-backup-folder-create-failed = Ezin izan da { $folder } karpeta sortu: { $error }
data-backup-folder-unavailable = { $folder } karpeta ez dago erabilgarri (disko bat deskonektatuta?).
data-backup-created = Kopia sortu da: { $size }
data-backup-failed = Ezin izan da kopia sortu. { $message }
data-backup-use-folder = Erabili karpeta hau
data-backup-restore-prompt = Leheneratu
data-backup-already-restoring = Jada kopia bat leheneratzen ari da.
data-backup-nb-restored = «{ $name }» berriro zure koadernoen artean dago.
data-backup-nb-restore-failed = Ezin izan da «{ $name }» leheneratu: { $error }
data-backup-nb-purged = «{ $name }» betiko ezabatu da.
data-backup-nb-purge-failed = Ezin izan da «{ $name }» ezabatu: { $error }
data-backup-meeting-running = Koaderno honetan bilera bat dago martxan. Itxaron amaitu arte.
data-backup-nb-trash-failed = Ezin izan da «{ $name }» zakarrontzira mugitu: { $error }
data-backup-folder-na = Karpeta ez dago erabilgarri.
data-backup-unit-minutes = minutu
data-backup-unit-hours = ordu
data-backup-unit-days = egun
data-backup-every-minutes = { $count ->
    [one] minutuero
   *[other] { $count } minutuz behin
}
data-backup-every-hours = { $count ->
    [one] orduro
   *[other] { $count } orduz behin
}
data-backup-every-days = { $count ->
    [one] egunero
   *[other] { $count } egunez behin
}
data-backup-progress-verifying = Egiaztatzen: { $what }… % { $pct }
data-backup-progress-copying = Kopiatzen: { $what }… % { $pct }
data-backup-cancelled = Kopia bertan behera utzi da. Ez da ezer gorde.
data-backup-intro = Kopia .foliobackup fitxategi bakar bat da, «{ $name }» osoarekin: orriak, historia eta eranskinak. Koadernoa enkriptatuta badago, kopia ere bai.
data-backup-frequency-detail = Kopia bat egiten da { $every } aldaketarik izan bada, eta koadernoa ixtean edo blokeatzean ere bai. 5 minutu eta 30 egun artean.
data-backup-no-documents = Ez da ordenagailu honetako Dokumentuak karpeta aurkitzen.
data-backup-last = Azken kopia: { $date }, { $size }, hemen: { $path }
data-backup-none-yet = Oraindik ez dago koaderno honen kopiarik.
data-backup-last-failed = Azken kopiak huts egin du ({ $date }): { $message }
data-backup-encrypted-tag = enkriptatuta
data-backup-trash-detail = Ezabatutako koadernoak { $days } egunez gordetzen dira eta gero bere kabuz ezabatzen dira.
data-backup-status-running = Babeskopia % { $pct }
data-backup-purge-title = «{ $name }» betiko ezabatu?
data-backup-checking-detail = Fitxategi bakoitza egiaztatzen da ezer ukitu aurretik. % { $pct }
data-backup-fact-encrypted-yes = Bai: irekitzean orduan zuen pasahitza eskatuko du
data-backup-restored-subtitle = «{ $name }» zure koadernoen artean dago jada.
data-backup-trash-row = Ezabatua: { $deleted } · betiko ezabatzeko data: { $purge }
data-backup-trash-subtitle = Ezabatutako koadernoak hemen gordetzen dira { $days } egunez; gero bere kabuz ezabatzen dira.
data-backup-folder-gone = Karpeta hau ez dago erabilgarri orain (disko bat deskonektatuta?). Kopiek huts egingo dute itzuli arte edo beste bat aukeratu arte.
data-backup-change = Aldatu…
data-backup-open-folder = Ireki karpeta
data-backup-folder = Karpeta
data-backup-use-default = Erabili karpeta lehenetsia
data-backup-auto-section = Kopia automatikoak
data-backup-auto = Egin kopia automatikoak
data-backup-auto-detail = Inoiz ez bilera batean: amaitu arte itxaroten da.
data-backup-keep = Gordetzen diren kopiak
data-backup-same-disk = Folioren disko berean dagoen kopia batek ez zaitu babesten diskoa hondatzen bada edo ordenagailua galtzen bada. Aukeratu beste disko bateko karpeta bat edo sinkronizatutako bat (OneDrive, Dropbox, iCloud…).
data-backup-now-row = Sortu kopia bat orain
data-backup-now-btn = Sortu kopia orain
data-backup-empty = Kopiarik ez
data-backup-empty-detail = Oraindik ez dago koaderno honen kopiarik aukeratutako karpetan.
data-backup-restore = Leheneratu…
data-backup-from-file = Leheneratu fitxategi batetik
data-backup-from-file-detail = Edozein .foliobackup kopia, koaderno honena edo beste batena. Beti koaderno berri bat sortzen da; ez da ezer gainidazten.
data-backup-from-file-btn = Leheneratu fitxategi batetik…
data-backup-now-section = Orain
data-backup-list-section = Koaderno honen kopiak
data-backup-danger = Arrisku-eremua
data-backup-trash = Koadernoen zakarrontzia
data-backup-open-trash = Ireki zakarrontzia
data-backup-delete-row = Ezabatu koaderno hau
data-backup-delete-row-detail = Koadernoen zakarrontzira doa; 30 egunez leheneratu dezakezu.
data-backup-delete-btn = Ezabatu koadernoa…
data-backup-section = Babeskopiak
data-backup-status-failed = Azken kopiak huts egin du
data-backup-status-folder = Kopien karpeta ez dago erabilgarri
data-backup-open-error = Ezin izan da koadernoa ireki
data-backup-err-new = Koaderno berria
data-backup-purge-confirm = Ezabatu betiko
data-backup-checking-title = Kopia egiaztatzen…
data-backup-confirm-title = Kopia hau leheneratu?
data-backup-confirm-sub = Kopia osorik dago. Koaderno berri bat sortuko da; ez da bat ere gainidazten.
data-backup-fact-notebook = Koadernoa
data-backup-fact-date = Kopiaren data
data-backup-fact-size = Tamaina
data-backup-restore-as-new = Leheneratu koaderno berri gisa
data-backup-restoring = Leheneratzen…
data-backup-restored-title = Kopia leheneratu da
data-backup-restored-encrypted = Enkriptatuta dago: irekitzean kopia egin zenean zuen pasahitza eskatuko dizu.
data-backup-not-now = Orain ez
data-backup-open-now = Ireki orain
data-backup-cannot-restore = Ezin da leheneratu
data-backup-trash-empty = Zakarrontzia hutsik dago.
data-backup-restore-short = Leheneratu
data-backup-no-notebook = Ez dago koadernorik irekita
data-backup-no-notebook-detail = Ireki koaderno bat bere babeskopiak ikusi eta sortzeko.
data-backup-frequency = Maiztasuna
data-backup-wait-meeting = Itxaron bilera amaitu arte
data-backup-full-checked = Kopia osoa, amaitzean egiaztatua
data-backup-purge-detail = Koadernoa, bere orriak eta eranskinak ordenagailu honetatik ezabatuko dira. Ezin da desegin.
data-backup-fact-new = Koaderno berria
data-backup-fact-encrypted = Enkriptatuta
data-backup-keep-detail = { $count ->
        [one] Koaderno honen azken kopia gordetzen da; zaharrena berria egiaztatu ondoren baino ez da ezabatzen.
       *[other] Koaderno honen azken { $count } kopiak gordetzen dira; zaharrena berria egiaztatu ondoren baino ez da ezabatzen.
    }
data-backup-far-section = Zerbitzaria edo NAS
data-backup-far-set = Kopiak zerbitzari edo NAS batean
data-backup-far-set-detail = WebDAV bidez edo sareko karpeta batean. Eranskinak behin bakarrik bidaltzen dira.
data-backup-far-set-btn = Konfiguratu…
data-backup-far-webdav = WebDAV
data-backup-far-address = Helbidea
data-backup-far-address-hint = nas.local:5005/kopiak
data-backup-far-user = Erabiltzailea
data-backup-far-password = Pasahitza
data-backup-far-choose = Aukeratu…
data-backup-far-no-folder = Ez da karpetarik aukeratu
data-backup-far-connect = Konektatu
data-backup-far-connecting = Probatzen…
data-backup-far-on = Kopiatu koaderno hau
data-backup-far-plain = Koaderno honek ez du pasahitzik: zerbitzarira sartzen denak irakurri ahal izango du.
data-backup-far-sealed = Enkriptatuta doa, koadernoa bezala.
data-backup-far-last = Azkena: { $date }
data-backup-far-none = Oraindik ez dago bat ere.
data-backup-far-now = Bidali bat orain
data-backup-far-now-btn = Bidali orain
data-backup-far-sending = Bidaltzen… % { $pct }
data-backup-far-stop = Utzi erabiltzeari
data-backup-far-stop-ask = Zerbitzari hau erabiltzeari utzi?
data-backup-far-stop-detail = Jada dituen kopiak han geratzen dira.
data-backup-far-here = Zerbitzariko kopiak
data-backup-far-others = { $count ->
    [one] Ikusi beste koaderno batena
   *[other] Ikusi beste { $count } koadernorenak
}
data-backup-far-others-hide = Ezkutatu beste koadernoenak
data-backup-far-status = Ezin izan da zerbitzarian kopiatu
data-backup-far-err-address = Helbide hori ez da baliozkoa.
data-backup-far-err-insecure = Zure saretik kanpo, helbideak https:// bidez hasi behar du
data-backup-far-err-password = Zerbitzariaren pasahitza falta da. Konfiguratu berriro.
data-backup-far-err-auth = Erabiltzailea edo pasahitza ez dira zuzenak, edo ezin du hor idatzi.
data-backup-far-err-full = Ez da lekurik geratzen zerbitzarian.
data-backup-far-err-not-dav = Hor ez dago WebDAV karpetarik.
data-backup-far-err-server = Zerbitzariak huts egin du ({ $code } kodea).
data-backup-far-err-cert = Zerbitzariaren ziurtagiria ez da fidagarria.
data-backup-far-err-offline = Ezin da zerbitzariarekin konektatu.
data-backup-far-err-denied = Ez dago karpeta horretan idazteko baimenik.
data-backup-far-err-folder = Karpeta ez dago erabilgarri.
