# Actualizador (crates/update): errores y motivos que ve la persona.

store-update-channel-stable = Estable
store-update-channel-beta = Beta
store-update-channel-nightly = Nightly

store-update-err-no-release-key = Aquesta versió de Folio encara no s'actualitza sola. Baixa l'última des de la pàgina de versions.
store-update-err-dev-build = Les compilacions de desenvolupament no s'actualitzen soles.
store-update-err-bad-index = La llista de versions no és vàlida ({ $why }).
store-update-err-bad-signature = La signatura de la llista de versions no és vàlida: no s'instal·la res.
store-update-err-unknown-key = La llista de versions està signada amb una clau desconeguda ({ $id }): no s'instal·la res.
store-update-err-stale-index = La llista de versions rebuda és més antiga que una de ja vista: s'ignora.
store-update-err-wrong-channel = S'ha demanat la llista del canal { $asked } i ha arribat la de { $got }: s'ignora.
store-update-err-no-asset = Aquesta versió no té instal·lador per a aquest sistema ({ $platform }).
store-update-err-forbidden-url = Folio no baixa d'aquesta adreça: { $url }
store-update-err-redirects = La baixada redirigeix massa vegades.
store-update-err-http = El servidor ha respost amb un error ({ $code }).
store-update-err-network = No s'ha pogut connectar: { $error }
store-update-err-wrong-size = La baixada no té la mida esperada ({ $got } bytes en lloc de { $expected }): es descarta.
store-update-err-hash = La baixada no coincideix amb la signada (SHA-256 diferent): es descarta.
store-update-err-cancelled = Cancel·lat.
store-update-err-busy = Ara no es pot actualitzar: { $what }.
store-update-err-backup-failed = No s'ha pogut fer la còpia de seguretat de «{ $notebook }» abans d'actualitzar ({ $reason }). No s'ha instal·lat res.
store-update-err-not-installed = Aquesta còpia de Folio no es pot actualitzar sola: { $why }
store-update-err-apply = No s'ha pogut aplicar l'actualització: { $error }
store-update-err-io = Error de disc: { $error }

store-update-why-unknown-exe = no se sap on és el programa
store-update-why-not-installer = no es va instal·lar amb l'instal·lador de Folio
store-update-why-store = l’actualitza Microsoft Store
store-update-why-not-bundle = no s'està executant des de Folio.app
store-update-why-not-appimage = no s'està executant des de l'AppImage de Folio

store-update-apply-cannot-write = no es pot escriure a { $path }: { $error }
store-update-apply-wrong-bundle = el paquet és «{ $found }», s'esperava «{ $expected }»
store-update-apply-no-program = al paquet li falta el programa
store-update-apply-many-apps = el ZIP conté més d'un .app
store-update-apply-empty-zip = el ZIP és buit
store-update-apply-swap-failed = no s'ha pogut canviar { $path } per la versió nova: { $error }
store-update-apply-nothing-downloaded = no hi ha cap actualització baixada

store-update-busy-meeting = hi ha una reunió que s'està gravant o processant
store-update-busy-backup = hi ha una còpia de seguretat en curs
store-update-busy-import = hi ha una importació o exportació en curs

store-update-net-resume = el servidor no ha reprès on se li havia demanat
store-update-net-cut = la baixada s'ha tallat ({ $have } de { $total } bytes)

store-update-index-newer-format = format més nou que aquesta versió de Folio
store-update-index-version = versió «{ $version }»
store-update-index-size = mida de { $platform }

store-update-not-applied = L'actualització a { $version } no s'ha aplicat: Folio continua a { $running }.

# Follow-up pass: remaining update errors
store-update-apply-wrong-os-installer = instal·lador de Windows en un altre sistema
store-update-apply-no-app-folder = carpeta de Folio.app
store-update-apply-no-appimage-folder = carpeta de l'AppImage
store-update-apply-no-dest-folder = destinació sense carpeta
store-update-apply-cannot-write-dir = no es pot escriure a { $path }: { $error }
store-update-apply-cannot-replace = no s'ha pogut reemplaçar { $path }: { $error }
store-update-apply-zip-unreadable = ZIP il·legible: { $error }
store-update-apply-zip-error = ZIP: { $error }
store-update-apply-zip-bad-path = ruta no permesa al ZIP: { $name }
store-update-apply-zip-not-one-app = el ZIP no conté només un .app: { $name }
store-update-apply-zip-bad-link = enllaç no permès al ZIP: { $name }
store-update-apply-plist-no-id = Info.plist sense identificador
store-update-apply-path = ruta
store-update-apply-swap-unsupported = l'intercanvi de carpetes només a macOS i Linux
store-update-apply-restart-prepare = no s'ha pogut preparar el reinici: { $error }
store-update-apply-open-failed = no s'ha pogut obrir { $path }: { $error }
store-update-apply-open-installer = no s'ha pogut obrir l'instal·lador: { $error }
store-update-index-not-list = no és una llista de versions de Folio
store-update-index-no-files = sense fitxers
store-update-index-sha = SHA-256 de { $platform }
store-update-index-not-signed = no és una llista signada de Folio
store-update-index-too-big = massa gran
store-update-index-unreadable = tallada o il·legible
