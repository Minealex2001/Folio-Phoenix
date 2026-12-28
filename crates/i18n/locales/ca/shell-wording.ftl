# Textos que dependen del sistema operativo (crates/app/src/wording.rs). Solo este fichero puede escribir
# «bandeja», «Windows», «Explorador» o «Ctrl»: una prueba lo vigila.
shell-wording-tray-windows = la safata
shell-wording-tray-linux = la safata
shell-wording-tray-macos = la barra de menús
shell-wording-tray-icon-windows = la icona de la safata
shell-wording-tray-icon-linux = la icona de la safata
shell-wording-tray-icon-macos = la icona de la barra de menús

shell-wording-subject-windows = Windows
shell-wording-subject-macos = macOS
shell-wording-subject-linux = El sistema

shell-wording-file-manager-windows = l'Explorador
shell-wording-file-manager-macos = el Finder
shell-wording-file-manager-linux = el gestor de fitxers

shell-wording-system-windows = Windows
shell-wording-system-macos = macOS
shell-wording-system-linux = Linux

shell-wording-key-store-windows = l'Administrador de credencials de Windows
shell-wording-key-store-macos = el Clauer de macOS
shell-wording-key-store-linux = el clauer del sistema
shell-wording-key-store-web = el magatzem d'aquest navegador

shell-wording-calendar-name-windows = Calendari de Windows
shell-wording-calendar-name-macos = Calendari de macOS
shell-wording-calendar-name-linux = Calendari del sistema
shell-wording-calendar-desc-macos = Els comptes que ja tens a Calendari del Mac, també Exchange o Outlook de la feina.
shell-wording-calendar-desc-windows = Els calendaris dels comptes que tens afegits a Windows.
shell-wording-calendar-desc-linux = Els calendaris de GNOME Calendar i Evolution, amb els seus comptes.
shell-wording-calendar-prompt-macos = macOS et preguntarà si Folio pot accedir als teus calendaris. La finestra parla d'«accés complet» perquè macOS no té un permís només de lectura, però Folio només llegeix.
shell-wording-calendar-prompt-windows = Windows et pot preguntar si Folio pot accedir al teu calendari.
shell-wording-calendar-go-allow = Dona accés
shell-wording-calendar-go-search = Busca calendaris
shell-wording-calendar-allow-macos = Dona-li permís a Configuració del Sistema › Privadesa i seguretat › Calendaris i torna-ho a comprovar.
shell-wording-calendar-allow-windows = Dona-li permís a Configuració › Privadesa i seguretat › Calendari i torna-ho a comprovar.
shell-wording-calendar-allow-linux = Comprova que el calendari del sistema està en marxa i torna-ho a comprovar.

shell-wording-show-folder-windows = Mostra a l'Explorador
shell-wording-show-folder-macos = Mostra al Finder
shell-wording-show-folder-linux = Obre la carpeta

# Nombres de teclas (la clave interna es siempre la española: «Mayús», «Supr», «Intro»…).
shell-wording-key-shift = Maj
shell-wording-key-delete = Supr
shell-wording-key-enter = Retorn
shell-wording-key-space = Espai
shell-wording-key-click = clic
shell-wording-key-or-drag = o arrossega
shell-wording-key-ctrl = Ctrl

shell-wording-tray-notice-title = Folio continua a { $tray }
shell-wording-tray-notice-body = Tancar la finestra no tanca Folio. Per sortir del tot, fes servir «Surt de Folio» al menú d'aquesta icona.
shell-wording-tray-close-title = Continua a { $tray } en tancar la finestra
shell-wording-tray-close-detail-macos = Tancar la finestra no tanca Folio. Per sortir del tot, fes servir el menú de la seva icona a la barra de menús.
shell-wording-tray-close-detail-linux = Tancar la finestra no tanca Folio. Per sortir del tot, fes servir el menú de la icona de la safata. A GNOME, la icona només es veu amb l'extensió AppIndicator.
shell-wording-tray-close-detail-windows = Tancar la finestra no tanca Folio. Per sortir del tot, fes servir el menú de la icona de la safata.
shell-wording-minimize-title = Minimitza a { $tray }
shell-wording-minimize-detail = En minimitzar, la finestra s'amaga i Folio es queda a { $tray }.
shell-wording-tray-intro = Folio pot continuar disponible amb la finestra tancada: { $icon } obre la cerca, inicia una reunió o l'atura.
shell-wording-autostart-title-windows = Obre Folio en iniciar Windows
shell-wording-autostart-title-session = Obre Folio en iniciar la sessió
shell-wording-autostart-detail = Arrenca a { $tray }, sense finestra.

shell-wording-general-words-windows = safata segon pla tancar minimitzar iniciar windows arrencada registre log informes error fallada privadesa
shell-wording-general-words-macos = barra de menús safata segon pla tancar minimitzar iniciar sessió arrencada macos registre log informes error fallada privadesa
shell-wording-general-words-linux = safata segon pla tancar minimitzar iniciar sessió arrencada linux registre log informes error fallada privadesa

shell-wording-system-theme-note-windows = «Sistema» segueix el mode clar o fosc de Windows.
shell-wording-system-theme-note-macos = «Sistema» segueix el mode clar o fosc de macOS.
shell-wording-system-theme-note-web = «Sistema» segueix el mode clar o fosc del teu dispositiu.
shell-wording-system-theme-note-linux = «Sistema» segueix el mode clar o fosc de l'escriptori.
shell-wording-theme-note-windows = Sistema segueix el mode clar o fosc de Windows.
shell-wording-theme-note-macos = Sistema segueix el mode clar o fosc de macOS.
shell-wording-theme-note-linux = Sistema segueix el mode clar o fosc de l'escriptori.

shell-wording-mic-permission-windows = La primera vegada que gravis, Windows et pot demanar permís per al micròfon. Si «Privadesa › Micròfon» el té desactivat per a les aplicacions d'escriptori, Folio et porta a aquest ajust.
shell-wording-mic-permission-macos = La primera vegada que gravis, macOS et demanarà permís per fer servir el micròfon. Es canvia a Configuració del Sistema › Privadesa i seguretat › Micròfon.
shell-wording-mic-permission-linux = A Linux no cal donar permís: Folio fa servir el micròfon a través del servidor de so (PipeWire o PulseAudio).
shell-wording-mic-refused = { $system } no deixa que Folio faci servir el micròfon. No s'ha gravat res.
shell-wording-mic-refused-fix-macos = Es permet a Configuració del Sistema › Privadesa i seguretat › Micròfon.
shell-wording-mic-refused-fix-linux = Comprova els permisos del servidor de so (PipeWire o PulseAudio).
shell-wording-no-mic = { $system } no troba cap micròfon. Connecta'n un, o grava només l'àudio del sistema.
shell-wording-no-devices = { $system } no en troba cap

shell-wording-search-hint-macos = Busca amb ⌘K
shell-wording-search-hint-other = Busca amb Ctrl+K
shell-wording-search-task-macos = Prova ⌘K per buscar
shell-wording-search-task-other = Prova Ctrl+K per buscar

shell-wording-quick-title-hello = Windows Hello
shell-wording-quick-title-touch-id = Touch ID
shell-wording-quick-title-mac-password = Contrasenya del Mac
shell-wording-quick-title-keyring = Clauer del sistema
shell-wording-quick-button-hello = Fes servir Windows Hello
shell-wording-quick-button-touch-id = Fes servir Touch ID
shell-wording-quick-button-mac-password = Fes servir la contrasenya del Mac
shell-wording-quick-button-keyring = Obre amb el clauer
shell-wording-quick-detail-hello = Obre aquesta llibreta amb l'empremta, la cara o el PIN de Windows. La contrasenya continua funcionant.
shell-wording-quick-detail-touch-id = Obre aquesta llibreta amb Touch ID o amb la contrasenya del Mac. La contrasenya de la llibreta continua funcionant.
shell-wording-quick-detail-mac-password = Obre aquesta llibreta amb la contrasenya del Mac (aquest Mac no té Touch ID). La contrasenya de la llibreta continua funcionant.
shell-wording-quick-detail-keyring = Linux no ofereix empremta: la llibreta s'obre amb el clauer de la sessió, sense preguntar-te mentre la sessió estigui oberta. Un programa que s'executi amb el teu usuari podria llegir aquesta clau. La contrasenya continua funcionant.
shell-wording-quick-waiting-hello = Esperant Windows Hello…
shell-wording-quick-waiting-mac = Esperant que macOS comprovi que ets tu…
shell-wording-quick-waiting-keyring = Demanant la clau al clauer del sistema…
shell-wording-quick-no-keyring = No hi ha cap clauer en marxa (Secret Service: GNOME Keyring, KWallet o KeePassXC). Instal·la'n o obre'n un per fer-lo servir.
shell-wording-quick-mac-no-password = Aquest Mac no té contrasenya d'inici de sessió ni Touch ID, així que macOS no pot comprovar que ets tu.
shell-wording-quick-hello-missing = Windows Hello no està configurat en aquest equip. Configura'l a Configuració › Comptes › Opcions d'inici de sessió.
shell-wording-quick-hello-locked = Windows Hello està bloquejat per massa intents. Desbloqueja'l amb el PIN i torna-ho a provar.
shell-wording-quick-hello-error = Windows Hello no ha pogut completar l'operació
