# Folio fuera de su sitio: «Mover a Aplicaciones» (macOS) y «Añadir a las aplicaciones» (Linux).
# Pantallas de `crates/ui/mockup/instalador/` (MAC y LNX); las frases de Quill salen de ahí.
# $app es el nombre de la aplicación («Folio», «Folio Nightly»).

relocate-not-now = Agora non
relocate-start = Empezar
relocate-back = Volver
relocate-retry = Tentar de novo
relocate-keep-notebooks = As túas libretas quedan no teu equipo
relocate-in-apps = En Aplicacións
relocate-in-menu = Nas túas aplicacións
# $from y $to son versiones: «0.1.0 → 0.2.0».
relocate-versions = { $from } → { $to }

## macOS: mover a Aplicaciones
relocate-mac-title = Pon { $app } en Aplicacións
relocate-mac-lead-volume = Estalo abrindo desde a imaxe de disco. En Aplicacións actualízase só e atópalo no Launchpad e en Spotlight.
relocate-mac-lead-downloads = Estalo abrindo desde Descargas. En Aplicacións actualízase só e atópalo no Launchpad e en Spotlight.
relocate-mac-lead-temporary = Estalo abrindo desde un sitio temporal. En Aplicacións actualízase só e atópalo no Launchpad e en Spotlight.
relocate-mac-move = Mover a Aplicacións
relocate-mac-q-move = Ola! Son Quill. Antes de empezar, pásame a Aplicacións: así actualízome só.
relocate-mac-replace-title = Xa tes { $app } en Aplicacións
relocate-mac-replace-note = Substitúese só o programa. As túas libretas e os teus axustes non se tocan.
relocate-mac-replace = Substituír e abrir
relocate-mac-q-replace = Xa había un Folio máis antigo en Aplicacións. Cámbioo por este; as túas libretas, nin as toco.
relocate-mac-newer-title = En Aplicacións xa hai unha versión máis nova
relocate-mac-newer-note = A que tes en Aplicacións é igual ou máis nova ca esta. Mellor abrir esa: as túas libretas e os teus axustes non se tocan.
relocate-mac-open-existing = Abrir o de Aplicacións
relocate-mac-q-newer = Xa tes un igual ou máis novo en Aplicacións. Abramos ese.
relocate-mac-moving = Movendo a Aplicacións…
relocate-mac-copying = Copiando { $app }…
relocate-mac-reopening = Volvendo abrir desde Aplicacións e expulsando o disco…
relocate-mac-q-moving = Múdome… Ao rematar expulso o disco, que xa non fai falta.
relocate-mac-moved-title = { $app } está en Aplicacións
relocate-mac-moved-lead-disk = Actualizarase só. O disco xa está expulsado; podes borrar o ficheiro que descargaches.
relocate-mac-moved-lead = Actualizarase só. Podes borrar o ficheiro que descargaches.
relocate-mac-q-moved = Xa estou na casa! Agora, a túa primeira libreta.
relocate-mac-later-lead = Podes usar { $app } desde aquí, pero non se actualizará só. Pódelo mover cando queiras desde Axustes › Actualizacións.
relocate-mac-q-later = Vale, pero desde aquí non podo actualizarme. Lembrareicho en Axustes.

## Linux: añadir a las aplicaciones
relocate-linux-title = Engade { $app } ás túas aplicacións
relocate-linux-lead = Estalo abrindo como AppImage. Se o engades, aparece no menú, actualízase só no seu sitio e abre as túas copias de seguranza.
relocate-linux-fact-folder = Gárdase en ~/Applications, sen contrasinal
relocate-linux-add = Engadir ás aplicacións
relocate-linux-q-add = Ola! Son Quill. Se me engades ás túas aplicacións, atópasme no menú e actualízome só.
relocate-linux-replace-title = Xa tes { $app } nas túas aplicacións
relocate-linux-replace-note = Substitúese só o programa. As túas libretas e os teus axustes non se tocan.
relocate-linux-replace = Substituír e abrir
relocate-linux-q-replace = Xa había un Folio máis antigo nas túas aplicacións. Cámbioo por este; as túas libretas, nin as toco.
relocate-linux-newer-title = Nas túas aplicacións xa hai unha versión máis nova
relocate-linux-newer-note = A que tes nas túas aplicacións é igual ou máis nova ca esta. Mellor abrir esa: as túas libretas e os teus axustes non se tocan.
relocate-linux-open-existing = Abrir o das miñas aplicacións
relocate-linux-q-newer = Xa tes un igual ou máis novo nas túas aplicacións. Abramos ese.
relocate-linux-adding = Engadindo ás aplicacións…
relocate-linux-q-adding = Apúntome no menú…
relocate-linux-done-title = { $app } xa está nas túas aplicacións
relocate-linux-done-lead = Búscao no menú como calquera outra. Xa podes borrar o ficheiro que descargaches.
relocate-linux-q-done = Xa estou no menú! Agora, a túa primeira libreta.
relocate-linux-later-lead = Podes usar { $app } así; non aparecerá no menú. Pódelo engadir cando queiras desde Axustes › Actualizacións.
relocate-linux-q-later = Vale. Non sairei no menú, pero lembrareicho en Axustes.

## Las dos
relocate-later-title = De acordo
relocate-error-title = Non puiden rematalo
# $error es el motivo, en una frase.
relocate-error-lead = { $error } Podes tentalo de novo ou seguir como estás.
relocate-q-error = Vaia, non saíu ben. Podes tentalo de novo ou seguir como estás.
relocate-q-language = Vale, en galego.
relocate-error-write = Non podo escribir nese cartafol.
relocate-error-copy = Non puiden copiar { $app }.
relocate-error-open = Non puiden abrir a copia nova.

## Ajustes › Actualizaciones
relocate-settings-mac-title = Mover a Aplicacións
relocate-settings-mac-detail = Folio ábrese desde fóra de Aplicacións, así que non se actualiza só. Móveo e queda ao día, con Launchpad e Spotlight.
relocate-settings-linux-title = Engadir ás aplicacións
relocate-settings-linux-detail = Folio ábrese como un AppImage solto, sen entrada no menú. Engádeo e aparece nas túas aplicacións, abre as copias de seguranza e queda ao día.

## Entrada del menú de aplicaciones de Linux (.desktop)
relocate-desktop-comment = Notas, tarefas, calendario e reunións
