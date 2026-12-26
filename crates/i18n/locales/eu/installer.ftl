# Instalador propio de Windows (crates/setup, docs/INSTALADOR.md). Textos de la maqueta
# crates/ui/mockup/instalador/index.html. El instalador solo corre en Windows: el nombre del sistema llega en
# $system para que ningún texto lo escriba a mano (regla de crates/app/src/wording.rs).

## Ventana
installer-window-install = Instalatu { $app }
installer-window-uninstall = Desinstalatu { $app }
installer-lang-tip = Hizkuntza / Language
installer-minimize = Minimizatu
installer-close = Itxi
installer-lang-said = Ados, euskaraz.

## Bienvenida
installer-welcome-chip = Zuretzat soilik · administratzaile-baimenik gabe
installer-welcome-title = Instalatu { $app }
installer-welcome-lead = Zure oharrak, zereginak, egutegia eta bilerak, zure ordenagailuan.
installer-welcome-lead-nightly = Nightly aparte instalatzen da, bere datuekin: ez du zure Folio ukitzen.
installer-welcome-size = { $mb } MB hartzen ditu diskoan
installer-welcome-private = Zure koadernoak zure ordenagailuan geratzen dira
installer-license-before = Instalatzean onartzen duzu
installer-license-link = erabilera-lizentzia
installer-license-after = .
installer-options = Aukerak
installer-install = Instalatu
installer-q-welcome = Kaixo! Quill naiz. Folio berehala instalatuko dizut eta gero barruan lagunduko dizut.
installer-q-welcome-nightly = Kaixo! Nightly aparte doa, bere datuekin. Hemen azkena probatzen dugu.

## Bienvenida si ya está instalado
installer-update-chip = Instalatuta: { $from } → { $to }
installer-update-title = Eguneratu { $app }
installer-update-lead = Instalatutako bertsioa ordezkatzen da, karpeta berean eta zure lasterbide berberekin.
installer-update-callout = Zure koadernoak eta ezarpenak ez dira ukitzen.
installer-update-callout-inno = Aurreko instalazioa (instalatzaile zaharrarekin egina) bere kabuz kentzen da.
installer-update = Eguneratu
installer-q-update = Berriro hemen! { $version } bertsioa dakart. Zure koadernoak, ukitu ere ez.

## Opciones
installer-options-title = Aukerak
installer-options-where = Non instalatu
installer-options-change = Aldatu…
installer-options-pick = Aukeratu non instalatu { $app }
installer-options-space = { $need } MB behar ditu · { $free } libre { $drive } diskoan
installer-options-start = Lasterbidea Hasiera menuan
installer-options-start-sub = Edozein aplikazio bezala bilatzeko
installer-options-desktop = Lasterbidea mahaigainean
installer-options-launch = Ireki { $app } amaitzean
installer-back = Atzera
installer-q-options = Nahi duzun bezala utziko dut. Zalantza baduzu, ohikoa ondo dago.
installer-q-desktop-on = Mahaigainera, eskura.
installer-q-desktop-off = Mahaigainik gabe. Garbiago.
installer-q-start-on = Hasiera menuan, dena bilatzen den lekuan.
installer-q-start-off = Hasiera menurik gabe… gogoratu beharko duzu non nagoen.
installer-q-launch-on = Amaitu bezain laster, barruan ikusiko dugu elkar.
installer-q-launch-off = Ados. Nahi duzunean itxarongo dizut.

## Licencia
installer-license-title = Erabilera-lizentzia
installer-q-license = Letra txikia. Hartu behar duzun denbora.

## Folio está abierto
installer-busy-chip = Itxi egin behar da jarraitzeko
installer-busy-title = { $app } irekita dago
installer-busy-lead = Guk itxiko dugu. Foliok dena gordetzen du itxi aurretik eta amaitzean berriro irekitzen da.
installer-busy-lead-uninstall = Guk itxiko dugu. Foliok dena gordetzen du itxi aurretik.
installer-busy-callout = Bilera bat grabatzen ari bada ez da ixten: amaitu bilera eta instalatzaileak bere kabuz jarraituko du.
installer-busy-continue = Itxi { $app } eta jarraitu
installer-cancel = Utzi
installer-q-busy = Folio irekita dago. Neuk itxiko dut: joan aurretik dena gordetzen du.

## Instalando
installer-progress-installing = Instalatzen…
installer-progress-updating = Eguneratzen…
installer-progress-note = Beste gauza batzuekin jarrai dezakezu; amaitzean abisatuko dizugu.
installer-progress-cancelling = Desegiten…
installer-step-close = Aurreko bertsioa ixten
installer-step-copy = Folio kopiatzen
installer-step-engines = Bileren eta Quillen motorra
installer-step-shortcuts = Lasterbideak
installer-step-register = { $system }: Aplikazioetan erregistratzen
installer-step-mb = { $done } / { $total } MB
installer-q-step-close = Lehenik aurreko bertsioa itxiko dut.
installer-q-step-copy = Orain Folio kopiatuko dut. Hau da gehien irauten duena.
installer-q-step-engines = Nire motorra eta bilerena. Haiek gabe ez zaitut entzuten ezta erantzuten ere.
installer-q-step-shortcuts = Lasterbideak, azkar elkar aurkitzeko.
installer-q-step-register = { $system }: Aplikazioetan izena emango dut. Ia-ia.
installer-q-cancelled = Deseginda. Dena lehen bezala dago.

## Listo
installer-done-title = { $app } instalatuta dago
installer-done-where-start = Hasiera menuan aurkituko duzu.
installer-done-where-both = Hasiera menuan eta mahaigainean aurkituko duzu.
installer-done-where-desktop = Mahaigainean aurkituko duzu.
installer-done-where-folder = Hemen aurkituko duzu: { $dir }.
installer-done-first = Irekitzean, Quillek zure lehen koadernoa sortzen lagunduko dizu.
installer-open = Ireki { $app }
installer-q-done = Eginda! Folio irekitzean zure lehen koadernoa sortzen lagunduko dizut.
installer-q-done-update = Eginda! { $version } bertsioa duzu jada. Berritasunak barruan kontatuko dizkizut.

## Error
installer-error-title = Ezin izan da instalatu
installer-error-title-uninstall = Ezin izan da desinstalatu
installer-error-space = Ez da lekurik geratzen { $drive } diskoan. { $need } MB behar dira eta { $free } MB geratzen dira. Egin lekua edo aukeratu beste karpeta bat.
installer-error-folder = Ezin da karpeta horretan idatzi. Aukeratu beste bat edo saiatu berriro.
installer-error-damaged = Instalatzailea hondatuta dago. Deskargatu berriro Folioren orritik.
installer-error-inno = Ezin izan da aurreko bertsioa kendu. Saiatu berriro.
installer-error-not-installed = Hemen ez dago kentzeko { $app } instalaziorik.
installer-error-other = Zerbait ez da ondo joan. Saiatu berriro; errepikatzen bada, begiratu xehetasunak.
installer-error-callout = Ez da ezer erdizka utzi: zure ordenagailua lehen bezala dago.
installer-details = Xehetasunak
installer-another-folder = Beste karpeta bat
installer-retry = Saiatu berriro
installer-q-error-space = Ai, ez da sartzen. Egin leku pixka bat edo proba dezagun beste karpeta bat.
installer-q-error-folder = Karpeta horretan ez didate idazten uzten. Proba dezagun beste bat.
installer-q-error-damaged = Instalatzaile hau hautsita iritsi da. Deskargatu berriro eta saiatuko gara.
installer-q-error-inno = Aurreko bertsioak ez du joan nahi. Nahi duzunean saiatuko naiz berriro.
installer-q-error-other = Ai, zerbait okertu da. Ez da ezer erdizka geratu.
installer-q-error-not-installed = Hemen ez dago biltzeko nire ezer.

## Desinstalar
installer-uninstall-title = Desinstalatu { $app }
installer-uninstall-lead = Programa, lasterbideak, Aplikazioetako sarrera, .foliobackup mota eta { $system }-ekin abiaraztea kentzen dira.
installer-uninstall-callout-strong = Zure koadernoak ez dira ezabatzen.
installer-uninstall-callout = Zure ordenagailuan jarraitzen dute eta Foliok aurkituko ditu berriro instalatzen baduzu.
installer-uninstall = Desinstalatu
installer-q-uninstall = Bazoaz? Zure koadernoak zure ordenagailuan geratzen dira, itzultzen bazara ere.
installer-progress-uninstalling = Desinstalatzen…
installer-ustep-close = Folio ixten
installer-ustep-files = Fitxategiak kentzen
installer-ustep-entries = Lasterbideak eta erregistroa kentzen
installer-q-uninstalling = Nire gauzak biltzen ditut…
installer-udone-title = { $app } desinstalatu da
installer-udone-lead = Zure koadernoak zure ordenagailuan daude oraindik. Egunen batean itzultzen bazara, hor egongo dira.
installer-udone-open-data = Ireki koadernoen karpeta
installer-q-udone = Laster arte. Hemen itxarongo dizut.
