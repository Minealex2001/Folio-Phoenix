# Textos que dependen del sistema operativo (crates/app/src/wording.rs). Solo este fichero puede escribir
# «bandeja», «Windows», «Explorador» o «Ctrl»: una prueba lo vigila.
shell-wording-tray-windows = bandexa
shell-wording-tray-linux = bandexa
shell-wording-tray-macos = barra de menús
shell-wording-tray-icon-windows = a icona da bandexa
shell-wording-tray-icon-linux = a icona da bandexa
shell-wording-tray-icon-macos = a icona da barra de menús

shell-wording-subject-windows = Windows
shell-wording-subject-macos = macOS
shell-wording-subject-linux = O sistema

shell-wording-file-manager-windows = o Explorador
shell-wording-file-manager-macos = o Finder
shell-wording-file-manager-linux = o xestor de ficheiros

shell-wording-system-windows = Windows
shell-wording-system-macos = macOS
shell-wording-system-linux = Linux

shell-wording-key-store-windows = o Administrador de credenciais de Windows
shell-wording-key-store-macos = o Chaveiro de macOS
shell-wording-key-store-linux = o chaveiro do sistema
shell-wording-key-store-web = o almacén deste navegador

shell-wording-calendar-name-windows = Calendario de Windows
shell-wording-calendar-name-macos = Calendario de macOS
shell-wording-calendar-name-linux = Calendario do sistema
shell-wording-calendar-desc-macos = As contas que xa tes en Calendario do Mac, tamén Exchange ou Outlook do traballo.
shell-wording-calendar-desc-windows = Os calendarios das contas que tes engadidas en Windows.
shell-wording-calendar-desc-linux = Os calendarios de GNOME Calendar e Evolution, coas súas contas.
shell-wording-calendar-prompt-macos = macOS preguntarache se Folio pode acceder aos teus calendarios. A xanela fala de «acceso completo» porque macOS non ten un permiso só de lectura, pero Folio só le.
shell-wording-calendar-prompt-windows = Windows pode preguntarche se Folio pode acceder ao teu calendario.
shell-wording-calendar-go-allow = Dar acceso
shell-wording-calendar-go-search = Buscar calendarios
shell-wording-calendar-allow-macos = Dálle permiso en Axustes do Sistema › Privacidade e seguranza › Calendarios e volve comprobalo.
shell-wording-calendar-allow-windows = Dálle permiso en Configuración › Privacidade e seguranza › Calendario e volve comprobalo.
shell-wording-calendar-allow-linux = Comproba que o calendario do sistema está en marcha e volve comprobalo.

shell-wording-show-folder-windows = Amosar no Explorador
shell-wording-show-folder-macos = Amosar no Finder
shell-wording-show-folder-linux = Abrir o cartafol

# Nombres de teclas (la clave interna es siempre la española: «Mayús», «Supr», «Intro»…).
shell-wording-key-shift = Maiús
shell-wording-key-delete = Supr
shell-wording-key-enter = Intro
shell-wording-key-space = Espazo
shell-wording-key-click = clic
shell-wording-key-or-drag = ou arrastra
shell-wording-key-ctrl = Ctrl

shell-wording-tray-notice-title = Folio segue na { $tray }
shell-wording-tray-notice-body = Pechar a xanela non pecha Folio. Para saír do todo, usa «Saír de Folio» no menú desta icona.
shell-wording-tray-close-title = Seguir na { $tray } ao pechar a xanela
shell-wording-tray-close-detail-macos = Pechar a xanela non pecha Folio. Para saír do todo, usa o menú da súa icona na barra de menús.
shell-wording-tray-close-detail-linux = Pechar a xanela non pecha Folio. Para saír do todo, usa o menú da icona da bandexa. En GNOME, a icona só se ve coa extensión AppIndicator.
shell-wording-tray-close-detail-windows = Pechar a xanela non pecha Folio. Para saír do todo, usa o menú da icona da bandexa.
shell-wording-minimize-title = Minimizar á { $tray }
shell-wording-minimize-detail = Ao minimizar, a xanela agóchase e Folio queda na { $tray }.
shell-wording-tray-intro = Folio pode seguir dispoñible coa xanela pechada: { $icon } abre a busca, comeza unha reunión ou detena.
shell-wording-autostart-title-windows = Abrir Folio ao iniciar Windows
shell-wording-autostart-title-session = Abrir Folio ao iniciar sesión
shell-wording-autostart-detail = Arrinca na { $tray }, sen xanela.

shell-wording-general-words-windows = bandexa segundo plano pechar minimizar iniciar windows arranque rexistro log informes fallo erro privacidade
shell-wording-general-words-macos = barra de menús bandexa segundo plano pechar minimizar iniciar sesión arranque macos rexistro log informes fallo erro privacidade
shell-wording-general-words-linux = bandexa segundo plano pechar minimizar iniciar sesión arranque linux rexistro log informes fallo erro privacidade

shell-wording-system-theme-note-windows = «Sistema» segue o modo claro ou escuro de Windows.
shell-wording-system-theme-note-macos = «Sistema» segue o modo claro ou escuro de macOS.
shell-wording-system-theme-note-web = «Sistema» segue o modo claro ou escuro do teu dispositivo.
shell-wording-system-theme-note-linux = «Sistema» segue o modo claro ou escuro do escritorio.
shell-wording-theme-note-windows = Sistema segue o modo claro ou escuro de Windows.
shell-wording-theme-note-macos = Sistema segue o modo claro ou escuro de macOS.
shell-wording-theme-note-linux = Sistema segue o modo claro ou escuro do escritorio.

shell-wording-mic-permission-windows = A primeira vez que graves, Windows pode pedirche permiso para o micrófono. Se «Privacidade › Micrófono» o ten apagado para as aplicacións de escritorio, Folio lévate a ese axuste.
shell-wording-mic-permission-macos = A primeira vez que graves, macOS pedirache permiso para usar o micrófono. Cámbiase en Axustes do Sistema › Privacidade e seguranza › Micrófono.
shell-wording-mic-permission-linux = En Linux non fai falta dar permiso: Folio usa o micrófono a través do servidor de son (PipeWire ou PulseAudio).
shell-wording-mic-refused = { $system } non deixa que Folio use o micrófono. Non se gravou nada.
shell-wording-mic-refused-fix-macos = Permítese en Axustes do Sistema › Privacidade e seguranza › Micrófono.
shell-wording-mic-refused-fix-linux = Comproba os permisos do servidor de son (PipeWire ou PulseAudio).
shell-wording-no-mic = { $system } non atopa ningún micrófono. Conecta un, ou grava só o audio do sistema.
shell-wording-no-devices = { $system } non atopa ningún

shell-wording-search-hint-macos = Buscar con ⌘K
shell-wording-search-hint-other = Buscar con Ctrl+K
shell-wording-search-task-macos = Probar ⌘K para buscar
shell-wording-search-task-other = Probar Ctrl+K para buscar

shell-wording-quick-title-hello = Windows Hello
shell-wording-quick-title-touch-id = Touch ID
shell-wording-quick-title-mac-password = Contrasinal do Mac
shell-wording-quick-title-keyring = Chaveiro do sistema
shell-wording-quick-button-hello = Usar Windows Hello
shell-wording-quick-button-touch-id = Usar Touch ID
shell-wording-quick-button-mac-password = Usar o contrasinal do Mac
shell-wording-quick-button-keyring = Abrir co chaveiro
shell-wording-quick-detail-hello = Abre esta libreta coa túa impresión dixital, o teu rostro ou o teu PIN de Windows. O contrasinal segue funcionando.
shell-wording-quick-detail-touch-id = Abre esta libreta con Touch ID ou co contrasinal do teu Mac. O contrasinal da libreta segue funcionando.
shell-wording-quick-detail-mac-password = Abre esta libreta co contrasinal do teu Mac (este Mac non ten Touch ID). O contrasinal da libreta segue funcionando.
shell-wording-quick-detail-keyring = Linux non ofrece impresión dixital: a libreta ábrese co chaveiro da túa sesión, sen preguntarche mentres a sesión estea aberta. Un programa que se execute co teu usuario podería ler esa chave. O contrasinal segue funcionando.
shell-wording-quick-waiting-hello = Agardando por Windows Hello…
shell-wording-quick-waiting-mac = Agardando a que macOS comprobe que es ti…
shell-wording-quick-waiting-keyring = Pedindo a chave ao chaveiro do sistema…
shell-wording-quick-no-keyring = Non hai ningún chaveiro en marcha (Secret Service: GNOME Keyring, KWallet ou KeePassXC). Instala ou abre un para usalo.
shell-wording-quick-mac-no-password = Este Mac non ten contrasinal de inicio de sesión nin Touch ID, así que macOS non pode comprobar que es ti.
shell-wording-quick-hello-missing = Windows Hello non está configurado neste equipo. Configúrao en Configuración › Contas › Opcións de inicio de sesión.
shell-wording-quick-hello-locked = Windows Hello está bloqueado por demasiados intentos. Desbloquéao co teu PIN e volve probar.
shell-wording-quick-hello-error = Windows Hello non puido completar a operación
