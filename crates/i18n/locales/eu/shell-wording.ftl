# Textos que dependen del sistema operativo (crates/app/src/wording.rs). Solo este fichero puede escribir
# «bandeja», «Windows», «Explorador» o «Ctrl»: una prueba lo vigila.
shell-wording-tray-windows = sistemaren erretilu
shell-wording-tray-linux = sistemaren erretilu
shell-wording-tray-macos = menu-barra
shell-wording-tray-icon-windows = sistemaren erretiluko ikonoa
shell-wording-tray-icon-linux = sistemaren erretiluko ikonoa
shell-wording-tray-icon-macos = menu-barrako ikonoa

shell-wording-subject-windows = Windows
shell-wording-subject-macos = macOS
shell-wording-subject-linux = Sistema

shell-wording-file-manager-windows = Explorer
shell-wording-file-manager-macos = Finder
shell-wording-file-manager-linux = fitxategi-kudeatzailea

shell-wording-system-windows = Windows
shell-wording-system-macos = macOS
shell-wording-system-linux = Linux

shell-wording-key-store-windows = Windows-eko Kredentzial-kudeatzailea
shell-wording-key-store-macos = macOS-eko giltzatakoa
shell-wording-key-store-linux = sistemaren giltzatakoa
shell-wording-key-store-web = nabigatzaile honen biltegia

shell-wording-calendar-name-windows = Windows-eko egutegia
shell-wording-calendar-name-macos = macOS-eko egutegia
shell-wording-calendar-name-linux = Sistemaren egutegia
shell-wording-calendar-desc-macos = Mac-eko Egutegia aplikazioan dituzun kontuak, baita laneko Exchange edo Outlook ere.
shell-wording-calendar-desc-windows = Windows-en gehituta dituzun kontuen egutegiak.
shell-wording-calendar-desc-linux = GNOME Calendar eta Evolution-eko egutegiak, beren kontuekin.
shell-wording-calendar-prompt-macos = macOS-ek galdetuko dizu ea Foliok zure egutegietara sar daitekeen. Leihoak «sarbide osoa» aipatzen du, macOS-ek ez duelako irakurtzeko baimen hutsik, baina Foliok irakurri baino ez du egiten.
shell-wording-calendar-prompt-windows = Windows-ek galdetu diezazuke ea Foliok zure egutegira sar daitekeen.
shell-wording-calendar-go-allow = Eman sarbidea
shell-wording-calendar-go-search = Bilatu egutegiak
shell-wording-calendar-allow-macos = Eman baimena hemen: Sistemaren Ezarpenak › Pribatutasuna eta segurtasuna › Egutegiak. Gero, egiaztatu berriro.
shell-wording-calendar-allow-windows = Eman baimena hemen: Ezarpenak › Pribatutasuna eta segurtasuna › Egutegia. Gero, egiaztatu berriro.
shell-wording-calendar-allow-linux = Egiaztatu sistemaren egutegia martxan dagoela eta saiatu berriro.

shell-wording-show-folder-windows = Erakutsi Explorer-en
shell-wording-show-folder-macos = Erakutsi Finder-en
shell-wording-show-folder-linux = Ireki karpeta

# Nombres de teclas (la clave interna es siempre la española: «Mayús», «Supr», «Intro»…).
shell-wording-key-shift = Maius
shell-wording-key-delete = Ezab
shell-wording-key-enter = Sartu
shell-wording-key-space = Zuriunea
shell-wording-key-click = klik
shell-wording-key-or-drag = edo arrastatu
shell-wording-key-ctrl = Ctrl

shell-wording-tray-notice-title = Folio { $tray } eremuan dago oraindik
shell-wording-tray-notice-body = Leihoa ixteak ez du Folio ixten. Erabat irteteko, erabili «Irten Foliotik» ikono honen menuan.
shell-wording-tray-close-title = Jarraitu { $tray } eremuan leihoa ixtean
shell-wording-tray-close-detail-macos = Leihoa ixteak ez du Folio ixten. Erabat irteteko, erabili menu-barrako bere ikonoaren menua.
shell-wording-tray-close-detail-linux = Leihoa ixteak ez du Folio ixten. Erabat irteteko, erabili sistemaren erretiluko ikonoaren menua. GNOMEn, ikonoa AppIndicator hedapenarekin soilik ikusten da.
shell-wording-tray-close-detail-windows = Leihoa ixteak ez du Folio ixten. Erabat irteteko, erabili sistemaren erretiluko ikonoaren menua.
shell-wording-minimize-title = Minimizatu { $tray } eremura
shell-wording-minimize-detail = Minimizatzean, leihoa ezkutatu egiten da eta Folio { $tray } eremuan geratzen da.
shell-wording-tray-intro = Folio erabilgarri egon daiteke leihoa itxita ere. Bilaketa ireki, bilera bat hasi edo gelditzeko: { $icon }.
shell-wording-autostart-title-windows = Ireki Folio Windows abiaraztean
shell-wording-autostart-title-session = Ireki Folio saioa hastean
shell-wording-autostart-detail = Leihorik gabe abiatzen da, { $tray } eremuan.

shell-wording-general-words-windows = erretilu bigarren plano itxi minimizatu abiarazi windows abio erregistro log txostenak hutsegite errore pribatutasun
shell-wording-general-words-macos = menu barra erretilu bigarren plano itxi minimizatu saio hasi abio macos erregistro log txostenak hutsegite errore pribatutasun
shell-wording-general-words-linux = erretilu bigarren plano itxi minimizatu saio hasi abio linux erregistro log txostenak hutsegite errore pribatutasun

shell-wording-system-theme-note-windows = «Sistema» aukerak Windows-en modu argi edo iluna jarraitzen du.
shell-wording-system-theme-note-macos = «Sistema» aukerak macOS-en modu argi edo iluna jarraitzen du.
shell-wording-system-theme-note-web = «Sistema» aukerak zure gailuaren modu argi edo iluna jarraitzen du.
shell-wording-system-theme-note-linux = «Sistema» aukerak mahaigainaren modu argi edo iluna jarraitzen du.
shell-wording-theme-note-windows = Sistema aukerak Windows-en modu argi edo iluna jarraitzen du.
shell-wording-theme-note-macos = Sistema aukerak macOS-en modu argi edo iluna jarraitzen du.
shell-wording-theme-note-linux = Sistema aukerak mahaigainaren modu argi edo iluna jarraitzen du.

shell-wording-mic-permission-windows = Lehen aldiz grabatzean, Windows-ek mikrofonorako baimena eska diezazuke. «Pribatutasuna › Mikrofonoa» ezarpenean mahaigaineko aplikazioentzat itzalita badago, Foliok ezarpen horretara eramango zaitu.
shell-wording-mic-permission-macos = Lehen aldiz grabatzean, macOS-ek mikrofonoa erabiltzeko baimena eskatuko dizu. Hemen aldatzen da: Sistemaren Ezarpenak › Pribatutasuna eta segurtasuna › Mikrofonoa.
shell-wording-mic-permission-linux = Linux-en ez da baimenik eman behar: Foliok soinu-zerbitzariaren bidez erabiltzen du mikrofonoa (PipeWire edo PulseAudio).
shell-wording-mic-refused = { $system }: Foliok ezin du mikrofonoa erabili. Ez da ezer grabatu.
shell-wording-mic-refused-fix-macos = Baimena hemen ematen da: Sistemaren Ezarpenak › Pribatutasuna eta segurtasuna › Mikrofonoa.
shell-wording-mic-refused-fix-linux = Egiaztatu soinu-zerbitzariaren baimenak (PipeWire edo PulseAudio).
shell-wording-no-mic = { $system }: ez da mikrofonorik aurkitu. Konektatu bat, edo grabatu sistemaren audioa soilik.
shell-wording-no-devices = { $system }: ez da bat ere aurkitu

shell-wording-search-hint-macos = Bilatu ⌘K bidez
shell-wording-search-hint-other = Bilatu Ctrl+K bidez
shell-wording-search-task-macos = Probatu ⌘K bilatzeko
shell-wording-search-task-other = Probatu Ctrl+K bilatzeko

shell-wording-quick-title-hello = Windows Hello
shell-wording-quick-title-touch-id = Touch ID
shell-wording-quick-title-mac-password = Mac-eko pasahitza
shell-wording-quick-title-keyring = Sistemaren giltzatakoa
shell-wording-quick-button-hello = Erabili Windows Hello
shell-wording-quick-button-touch-id = Erabili Touch ID
shell-wording-quick-button-mac-password = Erabili Mac-eko pasahitza
shell-wording-quick-button-keyring = Ireki giltzatakoarekin
shell-wording-quick-detail-hello = Ireki koaderno hau zure hatz-markarekin, aurpegiarekin edo Windows-eko PINarekin. Pasahitzak balio du oraindik.
shell-wording-quick-detail-touch-id = Ireki koaderno hau Touch ID-rekin edo zure Mac-eko pasahitzarekin. Koadernoaren pasahitzak balio du oraindik.
shell-wording-quick-detail-mac-password = Ireki koaderno hau zure Mac-eko pasahitzarekin (Mac honek ez du Touch ID-rik). Koadernoaren pasahitzak balio du oraindik.
shell-wording-quick-detail-keyring = Linux-ek ez du hatz-markarik eskaintzen: koadernoa zure saioaren giltzatakoarekin irekitzen da, galdetu gabe saioa irekita dagoen bitartean. Zure erabiltzailearekin exekutatzen den programa batek giltza hori irakur lezake. Pasahitzak balio du oraindik.
shell-wording-quick-waiting-hello = Windows Hello-ren zain…
shell-wording-quick-waiting-mac = macOS-ek zu zarela egiaztatu zain…
shell-wording-quick-waiting-keyring = Giltza sistemaren giltzatakoari eskatzen…
shell-wording-quick-no-keyring = Ez dago giltzatakorik martxan (Secret Service: GNOME Keyring, KWallet edo KeePassXC). Instalatu edo ireki bat erabiltzeko.
shell-wording-quick-mac-no-password = Mac honek ez du saio-hasierako pasahitzik ez Touch ID-rik; beraz, macOS-ek ezin du egiaztatu zu zarela.
shell-wording-quick-hello-missing = Windows Hello ez dago konfiguratuta ordenagailu honetan. Konfiguratu hemen: Ezarpenak › Kontuak › Saioa hasteko aukerak.
shell-wording-quick-hello-locked = Windows Hello blokeatuta dago saiakera gehiegiren ondorioz. Desblokeatu zure PINarekin eta saiatu berriro.
shell-wording-quick-hello-error = Windows Hello-k ezin izan du eragiketa osatu
