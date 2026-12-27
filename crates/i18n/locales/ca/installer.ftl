# Instalador propio de Windows (crates/setup, docs/INSTALADOR.md). Textos de la maqueta
# crates/ui/mockup/instalador/index.html. El instalador solo corre en Windows: el nombre del sistema llega en
# $system para que ningún texto lo escriba a mano (regla de crates/app/src/wording.rs).

## Ventana
installer-window-install = Instal·la { $app }
installer-window-uninstall = Desinstal·la { $app }
installer-lang-tip = Idioma / Language
installer-minimize = Minimitza
installer-close = Tanca
installer-lang-said = D'acord, en català.

## Bienvenida
installer-welcome-chip = Només per a tu · sense permisos d'administrador
installer-welcome-title = Instal·la { $app }
installer-welcome-lead = Les notes, tasques, calendari i reunions, al teu equip.
installer-welcome-lead-nightly = Nightly s'instal·la a part, amb les seves dades: no toca el teu Folio.
installer-welcome-size = Ocupa { $mb } MB al disc
installer-welcome-private = Les llibretes es queden al teu equip
installer-license-before = En instal·lar acceptes la
installer-license-link = llicència d'ús
installer-license-after = .
installer-options = Opcions
installer-install = Instal·la
installer-q-welcome = Hola! Soc Quill. T'instal·lo Folio en un moment i després t'acompanyo a dins.
installer-q-welcome-nightly = Hola! Nightly va a part, amb les seves dades. Aquí provem el més nou.

## Bienvenida si ya está instalado
installer-update-chip = Instal·lat: { $from } → { $to }
installer-update-title = Actualitza { $app }
installer-update-lead = Se substitueix la versió instal·lada, a la mateixa carpeta i amb els mateixos accessos directes.
installer-update-callout = Les llibretes i la configuració no es toquen.
installer-update-callout-inno = La instal·lació anterior (feta amb l'instal·lador antic) es retira sola.
installer-update = Actualitza
installer-q-update = Una altra vegada per aquí! Porto la { $version }. Les llibretes, ni les toco.

## Opciones
installer-options-title = Opcions
installer-options-where = On s'instal·la
installer-options-change = Canvia…
installer-options-pick = Tria on instal·lar { $app }
installer-options-space = Necessita { $need } MB · queden { $free } lliures a { $drive }
installer-options-start = Accés directe al menú Inici
installer-options-start-sub = Per cercar-lo com qualsevol aplicació
installer-options-desktop = Accés directe a l'escriptori
installer-options-launch = Obre { $app } en acabar
installer-back = Enrere
installer-q-options = Ho deixo com vulguis. Si dubtes, el de sempre va bé.
installer-q-desktop-on = A l'escriptori, a mà.
installer-q-desktop-off = Sense escriptori. Més net.
installer-q-start-on = Al menú Inici, on es cerca tot.
installer-q-start-off = Sense menú Inici… hauràs de recordar on soc.
installer-q-launch-on = Tan bon punt acabi, ens veiem a dins.
installer-q-launch-off = D'acord. T'espero quan vulguis.

## Licencia
installer-license-title = Llicència d'ús
installer-q-license = La lletra petita. Pren-te el temps que calgui.

## Folio está abierto
installer-busy-chip = Cal tancar-lo per continuar
installer-busy-title = { $app } està obert
installer-busy-lead = El tanquem per tu. Folio ho desa tot abans de tancar-se i es torna a obrir en acabar.
installer-busy-lead-uninstall = El tanquem per tu. Folio ho desa tot abans de tancar-se.
installer-busy-callout = Si està gravant una reunió no es tanca: acaba la reunió i l'instal·lador continuarà sol.
installer-busy-continue = Tanca { $app } i continua
installer-cancel = Cancel·la
installer-q-busy = Folio està obert. El tanco jo: ho desa tot abans de marxar.

## Instalando
installer-progress-installing = S'està instal·lant…
installer-progress-updating = S'està actualitzant…
installer-progress-note = Pots continuar amb altres coses; t'avisarem en acabar.
installer-progress-cancelling = S'està desfent…
installer-step-close = Tancant la versió anterior
installer-step-copy = Copiant Folio
installer-step-engines = Motor de reunions i de Quill
installer-step-shortcuts = Accessos directes
installer-step-register = Registrant a les Aplicacions de { $system }
installer-step-mb = { $done } de { $total } MB
installer-q-step-close = Primer tanco la versió anterior.
installer-q-step-copy = Ara copio Folio. És el que triga més.
installer-q-step-engines = El meu motor i el de les reunions. Sense ells no et sento ni et contesto.
installer-q-step-shortcuts = Accessos directes, per trobar-nos ràpid.
installer-q-step-register = M'apunto a les Aplicacions de { $system }. Gairebé ja està.
installer-q-cancelled = Desfet. Tot està com abans.

## Listo
installer-done-title = { $app } està instal·lat
installer-done-where-start = El trobaràs al menú Inici.
installer-done-where-both = El trobaràs al menú Inici i a l'escriptori.
installer-done-where-desktop = El trobaràs a l'escriptori.
installer-done-where-folder = El trobaràs a { $dir }.
installer-done-first = En obrir-lo, Quill t'ajuda a crear la primera llibreta.
installer-open = Obre { $app }
installer-q-done = Fet! En obrir Folio t'ajudo a crear la primera llibreta.
installer-q-done-update = Fet! Ja tens la { $version }. Dins t'explico les novetats.

## Error
installer-error-title = No s'ha pogut instal·lar
installer-error-title-uninstall = No s'ha pogut desinstal·lar
installer-error-space = No queda lloc al disc { $drive }. Calen { $need } MB i en queden { $free } MB. Allibera espai o tria una altra carpeta.
installer-error-folder = No es pot escriure en aquesta carpeta. Tria'n una altra o torna-ho a provar.
installer-error-damaged = L'instal·lador està malmès. Torna'l a baixar de la pàgina de Folio.
installer-error-inno = No s'ha pogut retirar la versió anterior. Torna-ho a provar.
installer-error-not-installed = Aquí no hi ha cap { $app } instal·lat per treure.
installer-error-other = Alguna cosa no ha anat bé. Torna-ho a provar; si es repeteix, mira els detalls.
installer-error-callout = No s'ha deixat res a mitges: l'equip està com abans.
installer-details = Detalls
installer-another-folder = Una altra carpeta
installer-retry = Torna-ho a provar
installer-q-error-space = Vaja, no hi cap. Allibera una mica d'espai o provem una altra carpeta.
installer-q-error-folder = Aquesta carpeta no em deixa escriure. En provem una altra.
installer-q-error-damaged = Aquest instal·lador ha arribat trencat. Torna'l a baixar i ho intentem.
installer-q-error-inno = La versió anterior no vol marxar. Ho torno a provar quan vulguis.
installer-q-error-other = Vaja, alguna cosa s'ha torçat. No ha quedat res a mitges.
installer-q-error-not-installed = Aquí no hi ha res meu per recollir.

## Desinstalar
installer-uninstall-title = Desinstal·la { $app }
installer-uninstall-lead = Es treuen el programa, els accessos directes, l'entrada a Aplicacions, el tipus .foliobackup i l'arrencada amb { $system }.
installer-uninstall-callout-strong = Les llibretes no s'esborren.
installer-uninstall-callout = Continuen al teu equip i Folio les troba si el tornes a instal·lar.
installer-uninstall = Desinstal·la
installer-q-uninstall = Te'n vas? Les llibretes es queden al teu equip, per si tornes.
installer-progress-uninstalling = S'està desinstal·lant…
installer-ustep-close = Tancant Folio
installer-ustep-files = Traient els fitxers
installer-ustep-entries = Traient els accessos directes i el registre
installer-q-uninstalling = Recullo les meves coses…
installer-udone-title = { $app } s'ha desinstal·lat
installer-udone-lead = Les llibretes continuen al teu equip. Si algun dia tornes, hi seran.
installer-udone-open-data = Obre la carpeta de les llibretes
installer-q-udone = Fins aviat. Aquí t'espero.
