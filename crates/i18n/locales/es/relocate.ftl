# Folio fuera de su sitio: «Mover a Aplicaciones» (macOS) y «Añadir a las aplicaciones» (Linux).
# Pantallas de `crates/ui/mockup/instalador/` (MAC y LNX); las frases de Quill salen de ahí.
# $app es el nombre de la aplicación («Folio», «Folio Nightly»).

relocate-not-now = Ahora no
relocate-start = Empezar
relocate-back = Volver
relocate-retry = Reintentar
relocate-keep-notebooks = Tus libretas se quedan en tu equipo
relocate-in-apps = En Aplicaciones
relocate-in-menu = En tus aplicaciones
# $from y $to son versiones: «0.1.0 → 0.2.0».
relocate-versions = { $from } → { $to }

## macOS: mover a Aplicaciones
relocate-mac-title = Pon { $app } en Aplicaciones
relocate-mac-lead-volume = Lo estás abriendo desde la imagen de disco. En Aplicaciones se actualiza solo y lo encuentras en el Launchpad y en Spotlight.
relocate-mac-lead-downloads = Lo estás abriendo desde Descargas. En Aplicaciones se actualiza solo y lo encuentras en el Launchpad y en Spotlight.
relocate-mac-lead-temporary = Lo estás abriendo desde un sitio temporal. En Aplicaciones se actualiza solo y lo encuentras en el Launchpad y en Spotlight.
relocate-mac-move = Mover a Aplicaciones
relocate-mac-q-move = ¡Hola! Soy Quill. Antes de empezar, pongámonos en Aplicaciones: así me actualizo solo.
relocate-mac-replace-title = Ya tienes { $app } en Aplicaciones
relocate-mac-replace-note = Se sustituye solo el programa. Tus libretas y tus ajustes no se tocan.
relocate-mac-replace = Sustituir y abrir
relocate-mac-q-replace = Ya había un Folio más antiguo en Aplicaciones. Lo cambio por este; tus libretas, ni las toco.
relocate-mac-newer-title = En Aplicaciones ya hay una versión más nueva
relocate-mac-newer-note = La que tienes en Aplicaciones es igual o más nueva que esta. Mejor abrir esa: tus libretas y tus ajustes no se tocan.
relocate-mac-open-existing = Abrir el de Aplicaciones
relocate-mac-q-newer = Ya tienes uno igual o más nuevo en Aplicaciones. Abramos ese.
relocate-mac-moving = Moviendo a Aplicaciones…
relocate-mac-copying = Copiando { $app }…
relocate-mac-reopening = Volviendo a abrir desde Aplicaciones y expulsando el disco…
relocate-mac-q-moving = Me mudo… Al terminar expulso el disco, que ya no hace falta.
relocate-mac-moved-title = { $app } está en Aplicaciones
relocate-mac-moved-lead-disk = Se actualizará solo. El disco ya está expulsado; puedes borrar el fichero que descargaste.
relocate-mac-moved-lead = Se actualizará solo. Puedes borrar el fichero que descargaste.
relocate-mac-q-moved = ¡Ya estoy en casa! Ahora, tu primera libreta.
relocate-mac-later-lead = Puedes usar { $app } desde aquí, pero no se actualizará solo. Lo puedes mover cuando quieras desde Ajustes › Actualizaciones.
relocate-mac-q-later = Vale, pero desde aquí no puedo actualizarme. Te lo recordaré en Ajustes.

## Linux: añadir a las aplicaciones
relocate-linux-title = Añade { $app } a tus aplicaciones
relocate-linux-lead = Lo estás abriendo como AppImage. Si lo añades, aparece en el menú, se actualiza solo en su sitio y abre tus copias de seguridad.
relocate-linux-fact-folder = Se guarda en ~/Applications, sin contraseña
relocate-linux-add = Añadir a las aplicaciones
relocate-linux-q-add = ¡Hola! Soy Quill. Si me añades a tus aplicaciones, me encuentras en el menú y me actualizo solo.
relocate-linux-replace-title = Ya tienes { $app } en tus aplicaciones
relocate-linux-replace-note = Se sustituye solo el programa. Tus libretas y tus ajustes no se tocan.
relocate-linux-replace = Sustituir y abrir
relocate-linux-q-replace = Ya había un Folio más antiguo en tus aplicaciones. Lo cambio por este; tus libretas, ni las toco.
relocate-linux-newer-title = En tus aplicaciones ya hay una versión más nueva
relocate-linux-newer-note = La que tienes en tus aplicaciones es igual o más nueva que esta. Mejor abrir esa: tus libretas y tus ajustes no se tocan.
relocate-linux-open-existing = Abrir el de mis aplicaciones
relocate-linux-q-newer = Ya tienes uno igual o más nuevo en tus aplicaciones. Abramos ese.
relocate-linux-adding = Añadiendo a las aplicaciones…
relocate-linux-q-adding = Me apunto en el menú…
relocate-linux-done-title = { $app } ya está en tus aplicaciones
relocate-linux-done-lead = Búscalo en el menú como cualquier otra. Ya puedes borrar el fichero que descargaste.
relocate-linux-q-done = ¡Ya estoy en el menú! Ahora, tu primera libreta.
relocate-linux-later-lead = Puedes usar { $app } así; no aparecerá en el menú. Lo puedes añadir cuando quieras desde Ajustes › Actualizaciones.
relocate-linux-q-later = Vale. No saldré en el menú, pero te lo recordaré en Ajustes.

## Las dos
relocate-later-title = De acuerdo
relocate-error-title = No he podido terminarlo
# $error es el motivo, en una frase.
relocate-error-lead = { $error } Puedes reintentarlo o seguir como estás.
relocate-q-error = Uy, no ha salido bien. Puedes reintentarlo o seguir como estás.
relocate-q-language = Vale, en español.
relocate-error-write = No puedo escribir en esa carpeta.
relocate-error-copy = No he podido copiar { $app }.
relocate-error-open = No he podido abrir la copia nueva.

## Ajustes › Actualizaciones
relocate-settings-mac-title = Mover a Aplicaciones
relocate-settings-mac-detail = Folio se abre desde fuera de Aplicaciones, así que no se actualiza solo. Muévelo y se queda al día, con Launchpad y Spotlight.
relocate-settings-linux-title = Añadir a las aplicaciones
relocate-settings-linux-detail = Folio se abre como un AppImage suelto, sin entrada en el menú. Añádelo y aparece en tus aplicaciones, abre las copias de seguridad y se queda al día.

## Entrada del menú de aplicaciones de Linux (.desktop)
relocate-desktop-comment = Notas, tareas, calendario y reuniones
