# Textos que dependen del sistema operativo (crates/app/src/wording.rs). Solo este fichero puede escribir
# «bandeja», «Windows», «Explorador» o «Ctrl»: una prueba lo vigila.
shell-wording-tray-windows = la bandeja
shell-wording-tray-linux = la bandeja
shell-wording-tray-macos = la barra de menús
shell-wording-tray-icon-windows = el icono de la bandeja
shell-wording-tray-icon-linux = el icono de la bandeja
shell-wording-tray-icon-macos = el icono de la barra de menús

shell-wording-subject-windows = Windows
shell-wording-subject-macos = macOS
shell-wording-subject-linux = El sistema

shell-wording-file-manager-windows = el Explorador
shell-wording-file-manager-macos = el Finder
shell-wording-file-manager-linux = el gestor de archivos

shell-wording-system-windows = Windows
shell-wording-system-macos = macOS
shell-wording-system-linux = Linux

shell-wording-key-store-windows = el Administrador de credenciales de Windows
shell-wording-key-store-macos = el Llavero de macOS
shell-wording-key-store-linux = el llavero del sistema
shell-wording-key-store-web = el almacén de este navegador

shell-wording-calendar-name-windows = Calendario de Windows
shell-wording-calendar-name-macos = Calendario de macOS
shell-wording-calendar-name-linux = Calendario del sistema
shell-wording-calendar-desc-macos = Las cuentas que ya tienes en Calendario del Mac, también Exchange u Outlook del trabajo.
shell-wording-calendar-desc-windows = Los calendarios de las cuentas que tienes añadidas en Windows.
shell-wording-calendar-desc-linux = Los calendarios de GNOME Calendar y Evolution, con sus cuentas.
shell-wording-calendar-prompt-macos = macOS te preguntará si Folio puede acceder a tus calendarios. La ventana habla de «acceso completo» porque macOS no tiene un permiso solo de lectura, pero Folio solo lee.
shell-wording-calendar-prompt-windows = Windows puede preguntarte si Folio puede acceder a tu calendario.
shell-wording-calendar-go-allow = Dar acceso
shell-wording-calendar-go-search = Buscar calendarios
shell-wording-calendar-allow-macos = Dale permiso en Ajustes del Sistema › Privacidad y seguridad › Calendarios y vuelve a comprobarlo.
shell-wording-calendar-allow-windows = Dale permiso en Configuración › Privacidad y seguridad › Calendario y vuelve a comprobarlo.
shell-wording-calendar-allow-linux = Comprueba que el calendario del sistema está en marcha y vuelve a comprobarlo.

shell-wording-show-folder-windows = Mostrar en el Explorador
shell-wording-show-folder-macos = Mostrar en el Finder
shell-wording-show-folder-linux = Abrir la carpeta

# Nombres de teclas (la clave interna es siempre la española: «Mayús», «Supr», «Intro»…).
shell-wording-key-shift = Mayús
shell-wording-key-delete = Supr
shell-wording-key-enter = Intro
shell-wording-key-space = Espacio
shell-wording-key-click = clic
shell-wording-key-or-drag = o arrastra
shell-wording-key-ctrl = Ctrl

shell-wording-tray-notice-title = Folio sigue en { $tray }
shell-wording-tray-notice-body = Cerrar la ventana no cierra Folio. Para salir del todo, usa «Salir de Folio» en el menú de este icono.
shell-wording-tray-close-title = Seguir en { $tray } al cerrar la ventana
shell-wording-tray-close-detail-macos = Cerrar la ventana no cierra Folio. Para salir del todo, usa el menú de su icono en la barra de menús.
shell-wording-tray-close-detail-linux = Cerrar la ventana no cierra Folio. Para salir del todo, usa el menú del icono de la bandeja. En GNOME, el icono solo se ve con la extensión AppIndicator.
shell-wording-tray-close-detail-windows = Cerrar la ventana no cierra Folio. Para salir del todo, usa el menú del icono de la bandeja.
shell-wording-minimize-title = Minimizar a { $tray }
shell-wording-minimize-detail = Al minimizar, la ventana se oculta y Folio queda en { $tray }.
shell-wording-tray-intro = Folio puede seguir disponible con la ventana cerrada: { $icon } abre la búsqueda, empieza una reunión o la detiene.
shell-wording-autostart-title-windows = Abrir Folio al iniciar Windows
shell-wording-autostart-title-session = Abrir Folio al iniciar sesión
shell-wording-autostart-detail = Arranca en { $tray }, sin ventana.

shell-wording-general-words-windows = bandeja segundo plano cerrar minimizar iniciar windows arranque registro log informes fallo error privacidad
shell-wording-general-words-macos = barra de menús bandeja segundo plano cerrar minimizar iniciar sesión arranque macos registro log informes fallo error privacidad
shell-wording-general-words-linux = bandeja segundo plano cerrar minimizar iniciar sesión arranque linux registro log informes fallo error privacidad

shell-wording-system-theme-note-windows = «Sistema» sigue el modo claro u oscuro de Windows.
shell-wording-system-theme-note-macos = «Sistema» sigue el modo claro u oscuro de macOS.
shell-wording-system-theme-note-web = «Sistema» sigue el modo claro u oscuro de tu dispositivo.
shell-wording-system-theme-note-linux = «Sistema» sigue el modo claro u oscuro del escritorio.
shell-wording-theme-note-windows = Sistema sigue el modo claro u oscuro de Windows.
shell-wording-theme-note-macos = Sistema sigue el modo claro u oscuro de macOS.
shell-wording-theme-note-linux = Sistema sigue el modo claro u oscuro del escritorio.

shell-wording-mic-permission-windows = La primera vez que grabes, Windows puede pedirte permiso para el micrófono. Si «Privacidad › Micrófono» lo tiene apagado para las aplicaciones de escritorio, Folio te lleva a ese ajuste.
shell-wording-mic-permission-macos = La primera vez que grabes, macOS te pedirá permiso para usar el micrófono. Se cambia en Ajustes del Sistema › Privacidad y seguridad › Micrófono.
shell-wording-mic-permission-linux = En Linux no hace falta dar permiso: Folio usa el micrófono a través del servidor de sonido (PipeWire o PulseAudio).
shell-wording-mic-refused = { $system } no deja que Folio use el micrófono. Nada se ha grabado.
shell-wording-mic-refused-fix-macos = Se permite en Ajustes del Sistema › Privacidad y seguridad › Micrófono.
shell-wording-mic-refused-fix-linux = Comprueba los permisos del servidor de sonido (PipeWire o PulseAudio).
shell-wording-no-mic = { $system } no encuentra ningún micrófono. Conecta uno, o graba solo el audio del sistema.
shell-wording-no-devices = { $system } no encuentra ninguno

shell-wording-search-hint-macos = Buscar con ⌘K
shell-wording-search-hint-other = Buscar con Ctrl+K
shell-wording-search-task-macos = Probar ⌘K para buscar
shell-wording-search-task-other = Probar Ctrl+K para buscar

shell-wording-quick-title-hello = Windows Hello
shell-wording-quick-title-touch-id = Touch ID
shell-wording-quick-title-mac-password = Contraseña del Mac
shell-wording-quick-title-keyring = Llavero del sistema
shell-wording-quick-button-hello = Usar Windows Hello
shell-wording-quick-button-touch-id = Usar Touch ID
shell-wording-quick-button-mac-password = Usar la contraseña del Mac
shell-wording-quick-button-keyring = Abrir con el llavero
shell-wording-quick-detail-hello = Abre esta libreta con tu huella, tu rostro o tu PIN de Windows. La contraseña sigue funcionando.
shell-wording-quick-detail-touch-id = Abre esta libreta con Touch ID o con la contraseña de tu Mac. La contraseña de la libreta sigue funcionando.
shell-wording-quick-detail-mac-password = Abre esta libreta con la contraseña de tu Mac (este Mac no tiene Touch ID). La contraseña de la libreta sigue funcionando.
shell-wording-quick-detail-keyring = Linux no ofrece huella: la libreta se abre con el llavero de tu sesión, sin preguntarte mientras la sesión esté abierta. Un programa que se ejecute con tu usuario podría leer esa llave. La contraseña sigue funcionando.
shell-wording-quick-waiting-hello = Esperando a Windows Hello…
shell-wording-quick-waiting-mac = Esperando a que macOS compruebe que eres tú…
shell-wording-quick-waiting-keyring = Pidiendo la llave al llavero del sistema…
shell-wording-quick-no-keyring = No hay ningún llavero en marcha (Secret Service: GNOME Keyring, KWallet o KeePassXC). Instala o abre uno para usarlo.
shell-wording-quick-mac-no-password = Este Mac no tiene contraseña de inicio de sesión ni Touch ID, así que macOS no puede comprobar que eres tú.
shell-wording-quick-hello-missing = Windows Hello no está configurado en este equipo. Configúralo en Configuración › Cuentas › Opciones de inicio de sesión.
shell-wording-quick-hello-locked = Windows Hello está bloqueado por demasiados intentos. Desbloquéalo con tu PIN y vuelve a probar.
shell-wording-quick-hello-error = Windows Hello no pudo completar la operación
