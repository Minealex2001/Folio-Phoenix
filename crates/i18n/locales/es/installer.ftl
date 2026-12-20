# Instalador propio de Windows (crates/setup, docs/INSTALADOR.md). Textos de la maqueta
# crates/ui/mockup/instalador/index.html. El instalador solo corre en Windows: el nombre del sistema llega en
# $system para que ningún texto lo escriba a mano (regla de crates/app/src/wording.rs).

## Ventana
installer-window-install = Instalar { $app }
installer-window-uninstall = Desinstalar { $app }
installer-lang-tip = Idioma / Language
installer-minimize = Minimizar
installer-close = Cerrar
installer-lang-said = Vale, en español.

## Bienvenida
installer-welcome-chip = Solo para ti · sin permisos de administrador
installer-welcome-title = Instalar { $app }
installer-welcome-lead = Tus notas, tareas, calendario y reuniones, en tu equipo.
installer-welcome-lead-nightly = Nightly se instala aparte, con sus propios datos: no toca tu Folio.
installer-welcome-size = Ocupa { $mb } MB en tu disco
installer-welcome-private = Tus libretas se quedan en tu equipo
installer-license-before = Al instalar aceptas la
installer-license-link = licencia de uso
installer-license-after = .
installer-options = Opciones
installer-install = Instalar
installer-q-welcome = ¡Hola! Soy Quill. Te instalo Folio en un momento y luego te acompaño dentro.
installer-q-welcome-nightly = ¡Hola! Nightly va aparte, con sus propios datos. Aquí probamos lo último.

## Bienvenida si ya está instalado
installer-update-chip = Instalado: { $from } → { $to }
installer-update-title = Actualizar { $app }
installer-update-lead = Se sustituye la versión instalada, en la misma carpeta y con tus mismos accesos directos.
installer-update-callout = Tus libretas y tus ajustes no se tocan.
installer-update-callout-inno = La instalación anterior (hecha con el instalador antiguo) se retira sola.
installer-update = Actualizar
installer-q-update = ¡Otra vez por aquí! Traigo la { $version }. Tus libretas, ni las toco.

## Opciones
installer-options-title = Opciones
installer-options-where = Dónde instalar
installer-options-change = Cambiar…
installer-options-pick = Elige dónde instalar { $app }
installer-options-space = Necesita { $need } MB · quedan { $free } libres en { $drive }
installer-options-start = Acceso directo en el menú Inicio
installer-options-start-sub = Para buscarlo como cualquier aplicación
installer-options-desktop = Acceso directo en el escritorio
installer-options-launch = Abrir { $app } al terminar
installer-back = Atrás
installer-q-options = Lo dejo como prefieras. Si dudas, lo de siempre va bien.
installer-q-desktop-on = Al escritorio, a mano.
installer-q-desktop-off = Sin escritorio. Más limpio.
installer-q-start-on = En el menú Inicio, donde se busca todo.
installer-q-start-off = Sin menú Inicio… tendrás que acordarte de dónde estoy.
installer-q-launch-on = Nada más acabar, nos vemos dentro.
installer-q-launch-off = Vale. Te espero cuando quieras.

## Licencia
installer-license-title = Licencia de uso
installer-q-license = La letra pequeña. Tómate tu tiempo.

## Folio está abierto
installer-busy-chip = Hay que cerrarlo para seguir
installer-busy-title = { $app } está abierto
installer-busy-lead = Lo cerramos por ti. Folio guarda todo antes de cerrarse y vuelve a abrirse al terminar.
installer-busy-lead-uninstall = Lo cerramos por ti. Folio guarda todo antes de cerrarse.
installer-busy-callout = Si está grabando una reunión no se cierra: termina la reunión y el instalador seguirá solo.
installer-busy-continue = Cerrar { $app } y seguir
installer-cancel = Cancelar
installer-q-busy = Folio está abierto. Lo cierro yo: guarda todo antes de irse.

## Instalando
installer-progress-installing = Instalando…
installer-progress-updating = Actualizando…
installer-progress-note = Puedes seguir con otras cosas; te avisamos al terminar.
installer-progress-cancelling = Deshaciendo…
installer-step-close = Cerrando la versión anterior
installer-step-copy = Copiando Folio
installer-step-engines = Motor de reuniones y de Quill
installer-step-shortcuts = Accesos directos
installer-step-register = Registrando en Aplicaciones de { $system }
installer-step-mb = { $done } de { $total } MB
installer-q-step-close = Primero cierro la versión anterior.
installer-q-step-copy = Ahora copio Folio. Es lo que más tarda.
installer-q-step-engines = Mi motor y el de las reuniones. Sin ellos no te oigo ni te contesto.
installer-q-step-shortcuts = Accesos directos, para encontrarnos rápido.
installer-q-step-register = Me apunto en Aplicaciones de { $system }. Ya casi.
installer-q-cancelled = Deshecho. Todo está como antes.

## Listo
installer-done-title = { $app } está instalado
installer-done-where-start = Lo encontrarás en el menú Inicio.
installer-done-where-both = Lo encontrarás en el menú Inicio y en el escritorio.
installer-done-where-desktop = Lo encontrarás en el escritorio.
installer-done-where-folder = Lo encontrarás en { $dir }.
installer-done-first = Al abrirlo, Quill te ayuda a crear tu primera libreta.
installer-open = Abrir { $app }
installer-q-done = ¡Hecho! Al abrir Folio te ayudo a crear tu primera libreta.
installer-q-done-update = ¡Hecho! Ya tienes la { $version }. Te cuento lo nuevo dentro.

## Error
installer-error-title = No se pudo instalar
installer-error-title-uninstall = No se pudo desinstalar
installer-error-space = No queda sitio en el disco { $drive }. Hacen falta { $need } MB y quedan { $free } MB. Libera espacio o elige otra carpeta.
installer-error-folder = No se puede escribir en esa carpeta. Elige otra o vuelve a intentarlo.
installer-error-damaged = El instalador está dañado. Vuelve a descargarlo de la página de Folio.
installer-error-inno = No se pudo retirar la versión anterior. Vuelve a intentarlo.
installer-error-not-installed = Aquí no hay ningún { $app } instalado que quitar.
installer-error-other = Algo no salió bien. Vuelve a intentarlo; si se repite, mira los detalles.
installer-error-callout = No se ha dejado nada a medias: tu equipo está como antes.
installer-details = Detalles
installer-another-folder = Otra carpeta
installer-retry = Reintentar
installer-q-error-space = Vaya, no cabe. Libera algo de espacio o probamos otra carpeta.
installer-q-error-folder = Esa carpeta no me deja escribir. Probamos otra.
installer-q-error-damaged = Este instalador llegó roto. Descárgalo otra vez y lo intentamos.
installer-q-error-inno = La versión anterior no quiere irse. Lo intento otra vez cuando quieras.
installer-q-error-other = Vaya, algo se torció. Nada ha quedado a medias.
installer-q-error-not-installed = Aquí no hay nada mío que recoger.

## Desinstalar
installer-uninstall-title = Desinstalar { $app }
installer-uninstall-lead = Se quitan el programa, los accesos directos, su entrada en Aplicaciones, el tipo .foliobackup y el arranque con { $system }.
installer-uninstall-callout-strong = Tus libretas no se borran.
installer-uninstall-callout = Siguen en tu equipo y Folio las encuentra si lo vuelves a instalar.
installer-uninstall = Desinstalar
installer-q-uninstall = ¿Te vas? Tus libretas se quedan en tu equipo, por si vuelves.
installer-progress-uninstalling = Desinstalando…
installer-ustep-close = Cerrando Folio
installer-ustep-files = Quitando los ficheros
installer-ustep-entries = Quitando accesos directos y registro
installer-q-uninstalling = Recojo mis cosas…
installer-udone-title = { $app } se ha desinstalado
installer-udone-lead = Tus libretas siguen en tu equipo. Si algún día vuelves, estarán ahí.
installer-udone-open-data = Abrir la carpeta de las libretas
installer-q-udone = Hasta pronto. Aquí te espero.
