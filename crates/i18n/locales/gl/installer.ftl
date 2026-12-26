# Instalador propio de Windows (crates/setup, docs/INSTALADOR.md). Textos de la maqueta
# crates/ui/mockup/instalador/index.html. El instalador solo corre en Windows: el nombre del sistema llega en
# $system para que ningún texto lo escriba a mano (regla de crates/app/src/wording.rs).

## Ventana
installer-window-install = Instalar { $app }
installer-window-uninstall = Desinstalar { $app }
installer-lang-tip = Idioma / Language
installer-minimize = Minimizar
installer-close = Pechar
installer-lang-said = Vale, en galego.

## Bienvenida
installer-welcome-chip = Só para ti · sen permisos de administrador
installer-welcome-title = Instalar { $app }
installer-welcome-lead = As túas notas, tarefas, calendario e reunións, no teu equipo.
installer-welcome-lead-nightly = Nightly instálase á parte, cos seus propios datos: non toca o teu Folio.
installer-welcome-size = Ocupa { $mb } MB no teu disco
installer-welcome-private = As túas libretas quedan no teu equipo
installer-license-before = Ao instalar aceptas a
installer-license-link = licenza de uso
installer-license-after = .
installer-options = Opcións
installer-install = Instalar
installer-q-welcome = Ola! Son Quill. Instálote Folio nun momento e despois acompáñote dentro.
installer-q-welcome-nightly = Ola! Nightly vai á parte, cos seus propios datos. Aquí probamos o último.

## Bienvenida si ya está instalado
installer-update-chip = Instalado: { $from } → { $to }
installer-update-title = Actualizar { $app }
installer-update-lead = Substitúese a versión instalada, no mesmo cartafol e cos teus mesmos accesos directos.
installer-update-callout = As túas libretas e os teus axustes non se tocan.
installer-update-callout-inno = A instalación anterior (feita co instalador antigo) retírase soa.
installer-update = Actualizar
installer-q-update = Outra vez por aquí! Traio a { $version }. As túas libretas, nin as toco.

## Opciones
installer-options-title = Opcións
installer-options-where = Onde instalar
installer-options-change = Cambiar…
installer-options-pick = Elixe onde instalar { $app }
installer-options-space = Necesita { $need } MB · quedan { $free } libres en { $drive }
installer-options-start = Acceso directo no menú Inicio
installer-options-start-sub = Para buscalo como calquera aplicación
installer-options-desktop = Acceso directo no escritorio
installer-options-launch = Abrir { $app } ao rematar
installer-back = Atrás
installer-q-options = Déixoo como prefiras. Se dubidas, o de sempre vai ben.
installer-q-desktop-on = No escritorio, á man.
installer-q-desktop-off = Sen escritorio. Máis limpo.
installer-q-start-on = No menú Inicio, onde se busca todo.
installer-q-start-off = Sen menú Inicio… terás que lembrar onde estou.
installer-q-launch-on = En canto remate, vémonos dentro.
installer-q-launch-off = Vale. Agárdote cando queiras.

## Licencia
installer-license-title = Licenza de uso
installer-q-license = A letra pequena. Toma o teu tempo.

## Folio está abierto
installer-busy-chip = Hai que pechalo para seguir
installer-busy-title = { $app } está aberto
installer-busy-lead = Pechámolo por ti. Folio garda todo antes de pecharse e volve abrirse ao rematar.
installer-busy-lead-uninstall = Pechámolo por ti. Folio garda todo antes de pecharse.
installer-busy-callout = Se está gravando unha reunión non se pecha: remata a reunión e o instalador seguirá só.
installer-busy-continue = Pechar { $app } e seguir
installer-cancel = Cancelar
installer-q-busy = Folio está aberto. Péchoo eu: garda todo antes de marchar.

## Instalando
installer-progress-installing = Instalando…
installer-progress-updating = Actualizando…
installer-progress-note = Podes seguir con outras cousas; avisámoste ao rematar.
installer-progress-cancelling = Desfacendo…
installer-step-close = Pechando a versión anterior
installer-step-copy = Copiando Folio
installer-step-engines = Motor de reunións e de Quill
installer-step-shortcuts = Accesos directos
installer-step-register = Rexistrando en Aplicacións de { $system }
installer-step-mb = { $done } de { $total } MB
installer-q-step-close = Primeiro pecho a versión anterior.
installer-q-step-copy = Agora copio Folio. É o que máis tarda.
installer-q-step-engines = O meu motor e o das reunións. Sen eles nin te oio nin che contesto.
installer-q-step-shortcuts = Accesos directos, para atoparnos rápido.
installer-q-step-register = Apúntome en Aplicacións de { $system }. Xa case.
installer-q-cancelled = Desfeito. Todo está como antes.

## Listo
installer-done-title = { $app } está instalado
installer-done-where-start = Atoparalo no menú Inicio.
installer-done-where-both = Atoparalo no menú Inicio e no escritorio.
installer-done-where-desktop = Atoparalo no escritorio.
installer-done-where-folder = Atoparalo en { $dir }.
installer-done-first = Ao abrilo, Quill axúdache a crear a túa primeira libreta.
installer-open = Abrir { $app }
installer-q-done = Feito! Ao abrir Folio axúdoche a crear a túa primeira libreta.
installer-q-done-update = Feito! Xa tes a { $version }. Cóntoche o novo dentro.

## Error
installer-error-title = Non se puido instalar
installer-error-title-uninstall = Non se puido desinstalar
installer-error-space = Non queda sitio no disco { $drive }. Fan falta { $need } MB e quedan { $free } MB. Libera espazo ou elixe outro cartafol.
installer-error-folder = Non se pode escribir nese cartafol. Elixe outro ou téntao de novo.
installer-error-damaged = O instalador está danado. Volve descargalo da páxina de Folio.
installer-error-inno = Non se puido retirar a versión anterior. Téntao de novo.
installer-error-not-installed = Aquí non hai ningún { $app } instalado que quitar.
installer-error-other = Algo non saíu ben. Téntao de novo; se se repite, mira os detalles.
installer-error-callout = Non se deixou nada a medias: o teu equipo está como antes.
installer-details = Detalles
installer-another-folder = Outro cartafol
installer-retry = Tentar de novo
installer-q-error-space = Vaites, non cabe. Libera algo de espazo ou probamos outro cartafol.
installer-q-error-folder = Ese cartafol non me deixa escribir. Probamos outro.
installer-q-error-damaged = Este instalador chegou roto. Descárgao outra vez e tentámolo.
installer-q-error-inno = A versión anterior non quere marchar. Téntoo outra vez cando queiras.
installer-q-error-other = Vaites, algo torceu. Nada quedou a medias.
installer-q-error-not-installed = Aquí non hai nada meu que recoller.

## Desinstalar
installer-uninstall-title = Desinstalar { $app }
installer-uninstall-lead = Quítanse o programa, os accesos directos, a súa entrada en Aplicacións, o tipo .foliobackup e o arranque con { $system }.
installer-uninstall-callout-strong = As túas libretas non se borran.
installer-uninstall-callout = Seguen no teu equipo e Folio atópaas se o volves instalar.
installer-uninstall = Desinstalar
installer-q-uninstall = Marchas? As túas libretas quedan no teu equipo, por se volves.
installer-progress-uninstalling = Desinstalando…
installer-ustep-close = Pechando Folio
installer-ustep-files = Quitando os ficheiros
installer-ustep-entries = Quitando accesos directos e rexistro
installer-q-uninstalling = Recollo as miñas cousas…
installer-udone-title = { $app } desinstalouse
installer-udone-lead = As túas libretas seguen no teu equipo. Se algún día volves, estarán aí.
installer-udone-open-data = Abrir o cartafol das libretas
installer-q-udone = Ata logo. Aquí te agardo.
