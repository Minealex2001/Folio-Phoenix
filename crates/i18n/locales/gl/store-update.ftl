# Actualizador (crates/update): errores y motivos que ve la persona.

store-update-channel-stable = Estable
store-update-channel-beta = Beta
store-update-channel-nightly = Nightly

store-update-err-no-release-key = Esta versión de Folio aínda non se actualiza soa. Descarga a última desde a páxina de versións.
store-update-err-dev-build = As compilacións de desenvolvemento non se actualizan soas.
store-update-err-bad-index = A lista de versións non é válida ({ $why }).
store-update-err-bad-signature = A sinatura da lista de versións non é válida: non se instala nada.
store-update-err-unknown-key = A lista de versións está asinada cunha clave descoñecida ({ $id }): non se instala nada.
store-update-err-stale-index = A lista de versións recibida é máis antiga ca unha xa vista: ignórase.
store-update-err-wrong-channel = Pediuse a lista da canle { $asked } e chegou a de { $got }: ignórase.
store-update-err-no-asset = Esta versión non ten instalador para este sistema ({ $platform }).
store-update-err-forbidden-url = Folio non descarga deste enderezo: { $url }
store-update-err-redirects = A descarga redirixe demasiadas veces.
store-update-err-http = O servidor respondeu cun erro ({ $code }).
store-update-err-network = Non se puido conectar: { $error }
store-update-err-wrong-size = A descarga non ten o tamaño agardado ({ $got } bytes en lugar de { $expected }): descártase.
store-update-err-hash = A descarga non coincide coa asinada (SHA-256 distinto): descártase.
store-update-err-cancelled = Cancelado.
store-update-err-busy = Non se pode actualizar agora: { $what }.
store-update-err-backup-failed = Non se puido facer a copia de seguranza de «{ $notebook }» antes de actualizar ({ $reason }). Non se instalou nada.
store-update-err-not-installed = Esta copia de Folio non pode actualizarse soa: { $why }
store-update-err-apply = Non se puido aplicar a actualización: { $error }
store-update-err-io = Erro de disco: { $error }

store-update-why-unknown-exe = non se sabe onde está o programa
store-update-why-not-installer = non se instalou co instalador de Folio
store-update-why-store = actualízaa Microsoft Store
store-update-why-not-bundle = non se está executando desde Folio.app
store-update-why-not-appimage = non se está executando desde o AppImage de Folio

store-update-apply-cannot-write = non se pode escribir en { $path }: { $error }
store-update-apply-wrong-bundle = o paquete é «{ $found }», agardábase «{ $expected }»
store-update-apply-no-program = ao paquete fáltalle o programa
store-update-apply-many-apps = o ZIP contén máis dun .app
store-update-apply-empty-zip = o ZIP está baleiro
store-update-apply-swap-failed = non se puido cambiar { $path } pola versión nova: { $error }
store-update-apply-nothing-downloaded = non hai ningunha actualización descargada

store-update-busy-meeting = hai unha reunión gravándose ou procesándose
store-update-busy-backup = hai unha copia de seguranza en curso
store-update-busy-import = hai unha importación ou exportación en curso

store-update-net-resume = o servidor non retomou onde se pediu
store-update-net-cut = a descarga cortouse ({ $have } de { $total } bytes)

store-update-index-newer-format = formato máis novo que esta versión de Folio
store-update-index-version = versión «{ $version }»
store-update-index-size = tamaño de { $platform }

store-update-not-applied = A actualización á { $version } non se aplicou: Folio segue na { $running }.

# Follow-up pass: remaining update errors
store-update-apply-wrong-os-installer = instalador de Windows noutro sistema
store-update-apply-no-app-folder = cartafol de Folio.app
store-update-apply-no-appimage-folder = cartafol do AppImage
store-update-apply-no-dest-folder = destino sen cartafol
store-update-apply-cannot-write-dir = non se pode escribir en { $path }: { $error }
store-update-apply-cannot-replace = non se puido substituír { $path }: { $error }
store-update-apply-zip-unreadable = ZIP ilexible: { $error }
store-update-apply-zip-error = ZIP: { $error }
store-update-apply-zip-bad-path = ruta non permitida no ZIP: { $name }
store-update-apply-zip-not-one-app = o ZIP non contén só un .app: { $name }
store-update-apply-zip-bad-link = ligazón non permitida no ZIP: { $name }
store-update-apply-plist-no-id = Info.plist sen identificador
store-update-apply-path = ruta
store-update-apply-swap-unsupported = intercambio de cartafoles só en macOS e Linux
store-update-apply-restart-prepare = non se puido preparar o reinicio: { $error }
store-update-apply-open-failed = non se puido abrir { $path }: { $error }
store-update-apply-open-installer = non se puido abrir o instalador: { $error }
store-update-index-not-list = non é unha lista de versións de Folio
store-update-index-no-files = sen ficheiros
store-update-index-sha = SHA-256 de { $platform }
store-update-index-not-signed = non é unha lista asinada de Folio
store-update-index-too-big = demasiado grande
store-update-index-unreadable = cortada ou ilexible
