# Actualizador (crates/update): errores y motivos que ve la persona.

store-update-channel-stable = Egonkorra
store-update-channel-beta = Beta
store-update-channel-nightly = Nightly

store-update-err-no-release-key = Folioren bertsio hau oraindik ez da bere kabuz eguneratzen. Deskargatu azkena bertsioen orritik.
store-update-err-dev-build = Garapen-konpilazioak ez dira bere kabuz eguneratzen.
store-update-err-bad-index = Bertsioen zerrenda ez da baliozkoa ({ $why }).
store-update-err-bad-signature = Bertsioen zerrendaren sinadura ez da baliozkoa: ez da ezer instalatzen.
store-update-err-unknown-key = Bertsioen zerrenda gako ezezagun batekin sinatuta dago ({ $id }): ez da ezer instalatzen.
store-update-err-stale-index = Jasotako bertsioen zerrenda lehenago ikusitako bat baino zaharragoa da: baztertzen da.
store-update-err-wrong-channel = { $asked } kanalaren zerrenda eskatu da eta { $got } kanalarena iritsi da: baztertzen da.
store-update-err-no-asset = Bertsio honek ez du sistema honetarako instalatzailerik ({ $platform }).
store-update-err-forbidden-url = Foliok ez du helbide honetatik deskargatzen: { $url }
store-update-err-redirects = Deskargak birbideratze gehiegi egiten ditu.
store-update-err-http = Zerbitzariak errore batekin erantzun du ({ $code }).
store-update-err-network = Ezin izan da konektatu: { $error }
store-update-err-wrong-size = Deskargak ez du espero zen tamaina ({ $got } byte, { $expected } beharrean): baztertzen da.
store-update-err-hash = Deskarga ez dator bat sinatutakoarekin (SHA-256 desberdina): baztertzen da.
store-update-err-cancelled = Utzita.
store-update-err-busy = Ezin da orain eguneratu: { $what }.
store-update-err-backup-failed = Ezin izan da «{ $notebook }» koadernoaren babeskopia egin eguneratu aurretik ({ $reason }). Ez da ezer instalatu.
store-update-err-not-installed = Folioren kopia hau ezin da bere kabuz eguneratu: { $why }
store-update-err-apply = Ezin izan da eguneratzea aplikatu: { $error }
store-update-err-io = Disko-errorea: { $error }

store-update-why-unknown-exe = ez da ezagutzen programa non dagoen
store-update-why-not-installer = ez da Folioren instalatzailearekin instalatu
store-update-why-store = Microsoft Storek eguneratzen du
store-update-why-not-bundle = ez da Folio.app-etik exekutatzen ari
store-update-why-not-appimage = ez da Folioren AppImage-tik exekutatzen ari

store-update-apply-cannot-write = ezin da { $path } karpetan idatzi: { $error }
store-update-apply-wrong-bundle = paketea «{ $found }» da, «{ $expected }» espero zen
store-update-apply-no-program = paketeari programa falta zaio
store-update-apply-many-apps = ZIPak .app bat baino gehiago dauka
store-update-apply-empty-zip = ZIPa hutsik dago
store-update-apply-swap-failed = ezin izan da { $path } bertsio berriarekin ordezkatu: { $error }
store-update-apply-nothing-downloaded = ez dago deskargatutako eguneratzerik

store-update-busy-meeting = bilera bat grabatzen edo prozesatzen ari da
store-update-busy-backup = babeskopia bat egiten ari da
store-update-busy-import = inportazio edo esportazio bat egiten ari da

store-update-net-resume = zerbitzariak ez du eskatutako lekutik jarraitu
store-update-net-cut = deskarga eten egin da ({ $have }/{ $total } byte)

store-update-index-newer-format = Folioren bertsio hau baino formatu berriagoa
store-update-index-version = bertsioa: «{ $version }»
store-update-index-size = { $platform } plataformaren tamaina

store-update-not-applied = { $version } bertsiora eguneratzea ez da aplikatu: Folio { $running } bertsioan dago oraindik.

# Follow-up pass: remaining update errors
store-update-apply-wrong-os-installer = Windows-eko instalatzailea beste sistema batean
store-update-apply-no-app-folder = Folio.app karpeta
store-update-apply-no-appimage-folder = AppImage-ren karpeta
store-update-apply-no-dest-folder = helmugak ez du karpetarik
store-update-apply-cannot-write-dir = ezin da { $path } karpetan idatzi: { $error }
store-update-apply-cannot-replace = ezin izan da { $path } ordezkatu: { $error }
store-update-apply-zip-unreadable = ZIP irakurtezina: { $error }
store-update-apply-zip-error = ZIP: { $error }
store-update-apply-zip-bad-path = onartu gabeko bidea ZIPean: { $name }
store-update-apply-zip-not-one-app = ZIPak ez dauka .app bakarra soilik: { $name }
store-update-apply-zip-bad-link = onartu gabeko esteka ZIPean: { $name }
store-update-apply-plist-no-id = Info.plist identifikatzailerik gabe
store-update-apply-path = bidea
store-update-apply-swap-unsupported = karpeten trukea macOS eta Linux-en soilik
store-update-apply-restart-prepare = ezin izan da berrabiaraztea prestatu: { $error }
store-update-apply-open-failed = ezin izan da { $path } ireki: { $error }
store-update-apply-open-installer = ezin izan da instalatzailea ireki: { $error }
store-update-index-not-list = ez da Folioren bertsioen zerrenda bat
store-update-index-no-files = fitxategirik gabe
store-update-index-sha = { $platform } plataformaren SHA-256
store-update-index-not-signed = ez da Folioren zerrenda sinatu bat
store-update-index-too-big = handiegia
store-update-index-unreadable = moztuta edo irakurtezina
