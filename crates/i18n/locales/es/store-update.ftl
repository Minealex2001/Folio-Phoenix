# Actualizador (crates/update): errores y motivos que ve la persona.

store-update-channel-stable = Estable
store-update-channel-beta = Beta
store-update-channel-nightly = Nightly

store-update-err-no-release-key = Esta versión de Folio todavía no se actualiza sola. Descarga la última desde la página de versiones.
store-update-err-dev-build = Las compilaciones de desarrollo no se actualizan solas.
store-update-err-bad-index = La lista de versiones no es válida ({ $why }).
store-update-err-bad-signature = La firma de la lista de versiones no es válida: no se instala nada.
store-update-err-unknown-key = La lista de versiones está firmada con una clave desconocida ({ $id }): no se instala nada.
store-update-err-stale-index = La lista de versiones recibida es más antigua que una ya vista: se ignora.
store-update-err-wrong-channel = Se pidió la lista del canal { $asked } y llegó la de { $got }: se ignora.
store-update-err-no-asset = Esta versión no tiene instalador para este sistema ({ $platform }).
store-update-err-forbidden-url = Folio no descarga de esta dirección: { $url }
store-update-err-redirects = La descarga redirige demasiadas veces.
store-update-err-http = El servidor respondió con un error ({ $code }).
store-update-err-network = No se pudo conectar: { $error }
store-update-err-wrong-size = La descarga no tiene el tamaño esperado ({ $got } bytes en lugar de { $expected }): se descarta.
store-update-err-hash = La descarga no coincide con la firmada (SHA-256 distinto): se descarta.
store-update-err-cancelled = Cancelado.
store-update-err-busy = No se puede actualizar ahora: { $what }.
store-update-err-backup-failed = No se pudo hacer la copia de seguridad de «{ $notebook }» antes de actualizar ({ $reason }). No se ha instalado nada.
store-update-err-not-installed = Esta copia de Folio no puede actualizarse sola: { $why }
store-update-err-apply = No se pudo aplicar la actualización: { $error }
store-update-err-io = Error de disco: { $error }

store-update-why-unknown-exe = no se sabe dónde está el programa
store-update-why-not-installer = no se instaló con el instalador de Folio
store-update-why-store = la actualiza Microsoft Store
store-update-why-not-bundle = no se está ejecutando desde Folio.app
store-update-why-not-appimage = no se está ejecutando desde el AppImage de Folio

store-update-apply-cannot-write = no se puede escribir en { $path }: { $error }
store-update-apply-wrong-bundle = el paquete es «{ $found }», se esperaba «{ $expected }»
store-update-apply-no-program = al paquete le falta el programa
store-update-apply-many-apps = el ZIP contiene más de un .app
store-update-apply-empty-zip = el ZIP está vacío
store-update-apply-swap-failed = no se pudo cambiar { $path } por la versión nueva: { $error }
store-update-apply-nothing-downloaded = no hay ninguna actualización descargada

store-update-busy-meeting = hay una reunión grabándose o procesándose
store-update-busy-backup = hay una copia de seguridad en curso
store-update-busy-import = hay una importación o exportación en curso

store-update-net-resume = el servidor no reanudó donde se pidió
store-update-net-cut = la descarga se cortó ({ $have } de { $total } bytes)

store-update-index-newer-format = formato más nuevo que esta versión de Folio
store-update-index-version = versión «{ $version }»
store-update-index-size = tamaño de { $platform }

store-update-not-applied = La actualización a { $version } no se aplicó: Folio sigue en { $running }.

# Follow-up pass: remaining update errors
store-update-apply-wrong-os-installer = instalador de Windows en otro sistema
store-update-apply-no-app-folder = carpeta de Folio.app
store-update-apply-no-appimage-folder = carpeta del AppImage
store-update-apply-no-dest-folder = destino sin carpeta
store-update-apply-cannot-write-dir = no se puede escribir en { $path }: { $error }
store-update-apply-cannot-replace = no se pudo reemplazar { $path }: { $error }
store-update-apply-zip-unreadable = ZIP ilegible: { $error }
store-update-apply-zip-error = ZIP: { $error }
store-update-apply-zip-bad-path = ruta no permitida en el ZIP: { $name }
store-update-apply-zip-not-one-app = el ZIP no contiene solo un .app: { $name }
store-update-apply-zip-bad-link = enlace no permitido en el ZIP: { $name }
store-update-apply-plist-no-id = Info.plist sin identificador
store-update-apply-path = ruta
store-update-apply-swap-unsupported = intercambio de carpetas solo en macOS y Linux
store-update-apply-restart-prepare = no se pudo preparar el reinicio: { $error }
store-update-apply-open-failed = no se pudo abrir { $path }: { $error }
store-update-apply-open-installer = no se pudo abrir el instalador: { $error }
store-update-index-not-list = no es una lista de versiones de Folio
store-update-index-no-files = sin archivos
store-update-index-sha = SHA-256 de { $platform }
store-update-index-not-signed = no es una lista firmada de Folio
store-update-index-too-big = demasiado grande
store-update-index-unreadable = cortada o ilegible
