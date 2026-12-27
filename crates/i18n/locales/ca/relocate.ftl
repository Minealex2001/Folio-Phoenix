# Folio fuera de su sitio: «Mover a Aplicaciones» (macOS) y «Añadir a las aplicaciones» (Linux).
# Pantallas de `crates/ui/mockup/instalador/` (MAC y LNX); las frases de Quill salen de ahí.
# $app es el nombre de la aplicación («Folio», «Folio Nightly»).

relocate-not-now = Ara no
relocate-start = Comença
relocate-back = Torna
relocate-retry = Torna-ho a provar
relocate-keep-notebooks = Les llibretes es queden al teu equip
relocate-in-apps = A Aplicacions
relocate-in-menu = A les teves aplicacions
# $from y $to son versiones: «0.1.0 → 0.2.0».
relocate-versions = { $from } → { $to }

## macOS: mover a Aplicaciones
relocate-mac-title = Posa { $app } a Aplicacions
relocate-mac-lead-volume = L'estàs obrint des de la imatge de disc. A Aplicacions s'actualitza sol i el trobes al Launchpad i a Spotlight.
relocate-mac-lead-downloads = L'estàs obrint des de Baixades. A Aplicacions s'actualitza sol i el trobes al Launchpad i a Spotlight.
relocate-mac-lead-temporary = L'estàs obrint des d'un lloc temporal. A Aplicacions s'actualitza sol i el trobes al Launchpad i a Spotlight.
relocate-mac-move = Mou a Aplicacions
relocate-mac-q-move = Hola! Soc Quill. Abans de començar, posem-nos a Aplicacions: així m'actualitzo sol.
relocate-mac-replace-title = Ja tens { $app } a Aplicacions
relocate-mac-replace-note = Només se substitueix el programa. Les llibretes i la configuració no es toquen.
relocate-mac-replace = Substitueix i obre
relocate-mac-q-replace = Ja hi havia un Folio més antic a Aplicacions. El canvio per aquest; les llibretes, ni les toco.
relocate-mac-newer-title = A Aplicacions ja hi ha una versió més nova
relocate-mac-newer-note = La que tens a Aplicacions és igual o més nova que aquesta. Millor obrir aquella: les llibretes i la configuració no es toquen.
relocate-mac-open-existing = Obre el d'Aplicacions
relocate-mac-q-newer = Ja en tens un d'igual o més nou a Aplicacions. Obrim aquell.
relocate-mac-moving = Movent a Aplicacions…
relocate-mac-copying = Copiant { $app }…
relocate-mac-reopening = Tornant a obrir des d'Aplicacions i expulsant el disc…
relocate-mac-q-moving = Em mudo… En acabar expulso el disc, que ja no cal.
relocate-mac-moved-title = { $app } és a Aplicacions
relocate-mac-moved-lead-disk = S'actualitzarà sol. El disc ja està expulsat; pots suprimir el fitxer que vas baixar.
relocate-mac-moved-lead = S'actualitzarà sol. Pots suprimir el fitxer que vas baixar.
relocate-mac-q-moved = Ja soc a casa! Ara, la teva primera llibreta.
relocate-mac-later-lead = Pots fer servir { $app } des d'aquí, però no s'actualitzarà sol. El pots moure quan vulguis des de Configuració › Actualitzacions.
relocate-mac-q-later = D'acord, però des d'aquí no em puc actualitzar. T'ho recordaré a Configuració.

## Linux: añadir a las aplicaciones
relocate-linux-title = Afegeix { $app } a les teves aplicacions
relocate-linux-lead = L'estàs obrint com a AppImage. Si l'afegeixes, surt al menú, s'actualitza sol al seu lloc i obre les còpies de seguretat.
relocate-linux-fact-folder = Es desa a ~/Applications, sense contrasenya
relocate-linux-add = Afegeix a les aplicacions
relocate-linux-q-add = Hola! Soc Quill. Si m'afegeixes a les teves aplicacions, em trobaràs al menú i m'actualitzaré sol.
relocate-linux-replace-title = Ja tens { $app } a les teves aplicacions
relocate-linux-replace-note = Només se substitueix el programa. Les llibretes i la configuració no es toquen.
relocate-linux-replace = Substitueix i obre
relocate-linux-q-replace = Ja hi havia un Folio més antic a les teves aplicacions. El canvio per aquest; les llibretes, ni les toco.
relocate-linux-newer-title = A les teves aplicacions ja hi ha una versió més nova
relocate-linux-newer-note = La que tens a les teves aplicacions és igual o més nova que aquesta. Millor obrir aquella: les llibretes i la configuració no es toquen.
relocate-linux-open-existing = Obre el de les meves aplicacions
relocate-linux-q-newer = Ja en tens un d'igual o més nou a les teves aplicacions. Obrim aquell.
relocate-linux-adding = Afegint a les aplicacions…
relocate-linux-q-adding = M'apunto al menú…
relocate-linux-done-title = { $app } ja és a les teves aplicacions
relocate-linux-done-lead = Busca'l al menú com qualsevol altre programa. Ja pots suprimir el fitxer que vas baixar.
relocate-linux-q-done = Ja soc al menú! Ara, la teva primera llibreta.
relocate-linux-later-lead = Pots fer servir { $app } així; no apareixerà al menú. El pots afegir quan vulguis des de Configuració › Actualitzacions.
relocate-linux-q-later = D'acord. No sortiré al menú, però t'ho recordaré a Configuració.

## Las dos
relocate-later-title = D'acord
relocate-error-title = No ho he pogut acabar
# $error es el motivo, en una frase.
relocate-error-lead = { $error } Ho pots tornar a provar o continuar com estàs.
relocate-q-error = Ui, no ha anat bé. Ho pots tornar a provar o continuar com estàs.
relocate-q-language = D'acord, en català.
relocate-error-write = No puc escriure en aquesta carpeta.
relocate-error-copy = No he pogut copiar { $app }.
relocate-error-open = No he pogut obrir la còpia nova.

## Ajustes › Actualizaciones
relocate-settings-mac-title = Mou a Aplicacions
relocate-settings-mac-detail = Folio s'obre des de fora d'Aplicacions, així que no s'actualitza sol. Mou-lo i es mantindrà al dia, amb Launchpad i Spotlight.
relocate-settings-linux-title = Afegeix a les aplicacions
relocate-settings-linux-detail = Folio s'obre com un AppImage solt, sense entrada al menú. Afegeix-lo i sortirà a les teves aplicacions, obrirà les còpies de seguretat i es mantindrà al dia.

## Entrada del menú de aplicaciones de Linux (.desktop)
relocate-desktop-comment = Notes, tasques, calendari i reunions
