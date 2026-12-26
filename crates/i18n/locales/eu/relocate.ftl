# Folio fuera de su sitio: «Mover a Aplicaciones» (macOS) y «Añadir a las aplicaciones» (Linux).
# Pantallas de `crates/ui/mockup/instalador/` (MAC y LNX); las frases de Quill salen de ahí.
# $app es el nombre de la aplicación («Folio», «Folio Nightly»).

relocate-not-now = Orain ez
relocate-start = Hasi
relocate-back = Itzuli
relocate-retry = Saiatu berriro
relocate-keep-notebooks = Zure koadernoak zure ordenagailuan geratzen dira
relocate-in-apps = Aplikazioak karpetan
relocate-in-menu = Zure aplikazioetan
# $from y $to son versiones: «0.1.0 → 0.2.0».
relocate-versions = { $from } → { $to }

## macOS: mover a Aplicaciones
relocate-mac-title = Jarri { $app } Aplikazioak karpetan
relocate-mac-lead-volume = Disko-iruditik ari zara irekitzen. Aplikazioak karpetan bere kabuz eguneratzen da, eta Launchpad-en eta Spotlight-en aurkituko duzu.
relocate-mac-lead-downloads = Deskargak karpetatik ari zara irekitzen. Aplikazioak karpetan bere kabuz eguneratzen da, eta Launchpad-en eta Spotlight-en aurkituko duzu.
relocate-mac-lead-temporary = Behin-behineko leku batetik ari zara irekitzen. Aplikazioak karpetan bere kabuz eguneratzen da, eta Launchpad-en eta Spotlight-en aurkituko duzu.
relocate-mac-move = Eraman Aplikazioetara
relocate-mac-q-move = Kaixo! Quill naiz. Hasi aurretik, jar gaitezen Aplikazioak karpetan: horrela neure kabuz eguneratzen naiz.
relocate-mac-replace-title = { $app } badago Aplikazioak karpetan
relocate-mac-replace-note = Programa soilik ordezkatzen da. Zure koadernoak eta ezarpenak ez dira ukitzen.
relocate-mac-replace = Ordezkatu eta ireki
relocate-mac-q-replace = Bazen Folio zaharrago bat Aplikazioak karpetan. Honekin ordezkatzen dut; zure koadernoak ez ditut ukitu ere egiten.
relocate-mac-newer-title = Aplikazioak karpetan bertsio berriagoa dago
relocate-mac-newer-note = Aplikazioak karpetan daukazuna hau bezain berria edo berriagoa da. Hobe hura irekitzea: zure koadernoak eta ezarpenak ez dira ukitzen.
relocate-mac-open-existing = Ireki Aplikazioetakoa
relocate-mac-q-newer = Hau bezain berria edo berriagoa den bat duzu Aplikazioak karpetan. Ireki dezagun hura.
relocate-mac-moving = Aplikazioetara eramaten…
relocate-mac-copying = { $app } kopiatzen…
relocate-mac-reopening = Aplikazioak karpetatik berriro irekitzen eta diskoa egozten…
relocate-mac-q-moving = Etxez aldatzen ari naiz… Amaitzean diskoa egotziko dut, ez baita gehiago behar.
relocate-mac-moved-title = { $app } Aplikazioak karpetan dago
relocate-mac-moved-lead-disk = Bere kabuz eguneratuko da. Diskoa egotzita dago; deskargatu zenuen fitxategia ezaba dezakezu.
relocate-mac-moved-lead = Bere kabuz eguneratuko da. Deskargatu zenuen fitxategia ezaba dezakezu.
relocate-mac-q-moved = Etxean nago! Orain, zure lehen koadernoa.
relocate-mac-later-lead = { $app } hemendik erabil dezakezu, baina ez da bere kabuz eguneratuko. Nahi duzunean eraman dezakezu Ezarpenak › Eguneratzeak atalean.
relocate-mac-q-later = Ados, baina hemendik ezin dut neure burua eguneratu. Ezarpenetan gogoraraziko dizut.

## Linux: añadir a las aplicaciones
relocate-linux-title = Gehitu { $app } zure aplikazioetara
relocate-linux-lead = AppImage gisa ari zara irekitzen. Gehitzen baduzu, menuan agertuko da, bere lekuan eguneratuko da eta zure babeskopiak irekiko ditu.
relocate-linux-fact-folder = ~/Applications karpetan gordetzen da, pasahitzik gabe
relocate-linux-add = Gehitu aplikazioetara
relocate-linux-q-add = Kaixo! Quill naiz. Zure aplikazioetara gehitzen banauzu, menuan aurkituko nauzu eta neure kabuz eguneratuko naiz.
relocate-linux-replace-title = { $app } badago zure aplikazioetan
relocate-linux-replace-note = Programa soilik ordezkatzen da. Zure koadernoak eta ezarpenak ez dira ukitzen.
relocate-linux-replace = Ordezkatu eta ireki
relocate-linux-q-replace = Bazen Folio zaharrago bat zure aplikazioetan. Honekin ordezkatzen dut; zure koadernoak ez ditut ukitu ere egiten.
relocate-linux-newer-title = Zure aplikazioetan bertsio berriagoa dago
relocate-linux-newer-note = Zure aplikazioetan daukazuna hau bezain berria edo berriagoa da. Hobe hura irekitzea: zure koadernoak eta ezarpenak ez dira ukitzen.
relocate-linux-open-existing = Ireki nire aplikazioetakoa
relocate-linux-q-newer = Hau bezain berria edo berriagoa den bat duzu zure aplikazioetan. Ireki dezagun hura.
relocate-linux-adding = Aplikazioetara gehitzen…
relocate-linux-q-adding = Menuan izena ematen ari naiz…
relocate-linux-done-title = { $app } zure aplikazioetan dago
relocate-linux-done-lead = Bilatu menuan beste edozein bezala. Deskargatu zenuen fitxategia ezaba dezakezu.
relocate-linux-q-done = Menuan nago! Orain, zure lehen koadernoa.
relocate-linux-later-lead = { $app } horrela erabil dezakezu; ez da menuan agertuko. Nahi duzunean gehi dezakezu Ezarpenak › Eguneratzeak atalean.
relocate-linux-q-later = Ados. Ez naiz menuan agertuko, baina Ezarpenetan gogoraraziko dizut.

## Las dos
relocate-later-title = Ados
relocate-error-title = Ezin izan dut amaitu
# $error es el motivo, en una frase.
relocate-error-lead = { $error } Berriro saia zaitezke edo dagoen bezala jarraitu.
relocate-q-error = Ui, ez da ondo atera. Berriro saia zaitezke edo dagoen bezala jarraitu.
relocate-q-language = Ados, euskaraz.
relocate-error-write = Ezin dut karpeta horretan idatzi.
relocate-error-copy = Ezin izan dut { $app } kopiatu.
relocate-error-open = Ezin izan dut kopia berria ireki.

## Ajustes › Actualizaciones
relocate-settings-mac-title = Eraman Aplikazioetara
relocate-settings-mac-detail = Folio Aplikazioak karpetatik kanpo irekitzen da, beraz ez da bere kabuz eguneratzen. Eraman, eta eguneratuta egongo da, Launchpad eta Spotlight barne.
relocate-settings-linux-title = Gehitu aplikazioetara
relocate-settings-linux-detail = Folio AppImage solte gisa irekitzen da, menuan sarrerarik gabe. Gehitu, eta zure aplikazioetan agertuko da, babeskopiak irekiko ditu eta eguneratuta egongo da.

## Entrada del menú de aplicaciones de Linux (.desktop)
relocate-desktop-comment = Oharrak, zereginak, egutegia eta bilerak
