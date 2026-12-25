# Copias de seguridad: Ajustes, restaurar, papelera de libretas.

data-backup-every-integer = Escribe un número entero.
data-backup-every-range = Entre 5 minutos y 30 días.
data-backup-datetime = { $day } { $month } { $year }, { $time }
data-backup-size-bytes = { $count } bytes
data-backup-restored-name = { $name } (restaurada { $date })
data-backup-what-notebook = la libreta
data-backup-after-meeting = La copia se hará cuando termine la reunión.
data-backup-no-documents-choose = No se encuentra la carpeta Documentos de este equipo. Elige una carpeta para las copias.
data-backup-folder-create-failed = No se pudo crear la carpeta { $folder }: { $error }
data-backup-folder-unavailable = La carpeta { $folder } no está disponible (¿un disco desconectado?).
data-backup-created = Copia creada: { $size }
data-backup-failed = No se pudo crear la copia. { $message }
data-backup-use-folder = Usar esta carpeta
data-backup-restore-prompt = Restaurar
data-backup-already-restoring = Ya se está restaurando una copia.
data-backup-nb-restored = «{ $name }» vuelve a estar entre tus libretas.
data-backup-nb-restore-failed = No se pudo restaurar «{ $name }»: { $error }
data-backup-nb-purged = «{ $name }» se ha eliminado definitivamente.
data-backup-nb-purge-failed = No se pudo eliminar «{ $name }»: { $error }
data-backup-meeting-running = Hay una reunión en curso en esta libreta. Espera a que termine.
data-backup-nb-trash-failed = No se pudo mover «{ $name }» a la papelera: { $error }
data-backup-folder-na = La carpeta no está disponible.
data-backup-unit-minutes = minutos
data-backup-unit-hours = horas
data-backup-unit-days = días
data-backup-every-minutes = { $count ->
    [one] cada minuto
   *[other] cada { $count } minutos
}
data-backup-every-hours = { $count ->
    [one] cada hora
   *[other] cada { $count } horas
}
data-backup-every-days = { $count ->
    [one] cada día
   *[other] cada { $count } días
}
data-backup-progress-verifying = Comprobando { $what }… { $pct } %
data-backup-progress-copying = Copiando { $what }… { $pct } %
data-backup-cancelled = Copia cancelada. No se ha guardado nada.
data-backup-intro = Una copia es un solo archivo .foliobackup con toda «{ $name }»: páginas, historial y adjuntos. Si la libreta está cifrada, la copia también lo está.
data-backup-frequency-detail = Se hace una copia { $every } si hubo cambios, y también al cerrar o bloquear la libreta. Entre 5 minutos y 30 días.
data-backup-no-documents = No se encuentra la carpeta Documentos de este equipo.
data-backup-last = Última copia: { $date }, { $size }, en { $path }
data-backup-none-yet = Todavía no hay ninguna copia de esta libreta.
data-backup-last-failed = La última copia falló ({ $date }): { $message }
data-backup-encrypted-tag = cifrada
data-backup-trash-detail = Las libretas eliminadas se guardan { $days } días y luego se borran solas.
data-backup-status-running = Copia de seguridad { $pct } %
data-backup-purge-title = ¿Eliminar «{ $name }» definitivamente?
data-backup-checking-detail = Se comprueba cada archivo antes de tocar nada. { $pct } %
data-backup-fact-encrypted-yes = Sí: al abrirla pedirá la contraseña que tenía entonces
data-backup-restored-subtitle = «{ $name }» ya está entre tus libretas.
data-backup-trash-row = Eliminada el { $deleted } · se borrará el { $purge }
data-backup-trash-subtitle = Las libretas eliminadas se guardan aquí { $days } días; después se borran solas.
data-backup-folder-gone = Esta carpeta no está disponible ahora (¿un disco desconectado?). Las copias fallarán hasta que vuelva o elijas otra.
data-backup-change = Cambiar…
data-backup-open-folder = Abrir carpeta
data-backup-folder = Carpeta
data-backup-use-default = Usar la carpeta predeterminada
data-backup-auto-section = Copias automáticas
data-backup-auto = Hacer copias automáticas
data-backup-auto-detail = Nunca durante una reunión: se espera a que termine.
data-backup-keep = Copias que se guardan
data-backup-same-disk = Una copia en el mismo disco que Folio no te protege si ese disco se estropea o se pierde el equipo. Elige una carpeta en otro disco o una carpeta sincronizada (OneDrive, Dropbox, iCloud…).
data-backup-now-row = Crear una copia ahora
data-backup-now-btn = Crear copia ahora
data-backup-empty = Sin copias
data-backup-empty-detail = Todavía no hay copias de esta libreta en la carpeta elegida.
data-backup-restore = Restaurar…
data-backup-from-file = Restaurar desde un archivo
data-backup-from-file-detail = Cualquier copia .foliobackup, de esta u otra libreta. Siempre se crea una libreta nueva; no se sobrescribe nada.
data-backup-from-file-btn = Restaurar desde un archivo…
data-backup-now-section = Ahora
data-backup-list-section = Copias de esta libreta
data-backup-danger = Zona de peligro
data-backup-trash = Papelera de libretas
data-backup-open-trash = Abrir papelera
data-backup-delete-row = Eliminar esta libreta
data-backup-delete-row-detail = Va a la papelera de libretas; puedes restaurarla durante 30 días.
data-backup-delete-btn = Eliminar libreta…
data-backup-section = Copias de seguridad
data-backup-status-failed = La última copia falló
data-backup-status-folder = Carpeta de copias no disponible
data-backup-open-error = No se pudo abrir la libreta
data-backup-err-new = Nueva libreta
data-backup-purge-confirm = Eliminar definitivamente
data-backup-checking-title = Comprobando la copia…
data-backup-confirm-title = ¿Restaurar esta copia?
data-backup-confirm-sub = La copia está completa. Se creará una libreta nueva; no se sobrescribe ninguna.
data-backup-fact-notebook = Libreta
data-backup-fact-date = Copia del
data-backup-fact-size = Tamaño
data-backup-restore-as-new = Restaurar como libreta nueva
data-backup-restoring = Restaurando…
data-backup-restored-title = Copia restaurada
data-backup-restored-encrypted = Está cifrada: al abrirla te pedirá la contraseña que tenía cuando se hizo la copia.
data-backup-not-now = Ahora no
data-backup-open-now = Abrirla ahora
data-backup-cannot-restore = No se puede restaurar
data-backup-trash-empty = La papelera está vacía.
data-backup-restore-short = Restaurar
data-backup-no-notebook = No hay una libreta abierta
data-backup-no-notebook-detail = Abre una libreta para ver y crear sus copias de seguridad.
data-backup-frequency = Frecuencia
data-backup-wait-meeting = Espera a que termine la reunión
data-backup-full-checked = Copia completa, comprobada al terminar
data-backup-purge-detail = Se borrarán de este equipo la libreta, sus páginas y sus adjuntos. No se puede deshacer.
data-backup-fact-new = Libreta nueva
data-backup-fact-encrypted = Cifrada
data-backup-keep-detail = { $count ->
        [one] Se guarda la última copia de esta libreta; la más antigua se borra solo después de comprobar la nueva.
       *[other] Se guardan las últimas { $count } de esta libreta; la más antigua se borra solo después de comprobar la nueva.
    }
data-backup-far-section = Servidor o NAS
data-backup-far-set = Copias en un servidor o NAS
data-backup-far-set-detail = Con WebDAV o en una carpeta de red. Los archivos adjuntos solo se envían una vez.
data-backup-far-set-btn = Configurar…
data-backup-far-webdav = WebDAV
data-backup-far-address = Dirección
data-backup-far-address-hint = nas.local:5005/copias
data-backup-far-user = Usuario
data-backup-far-password = Contraseña
data-backup-far-choose = Elegir…
data-backup-far-no-folder = Ninguna carpeta elegida
data-backup-far-connect = Conectar
data-backup-far-connecting = Probando…
data-backup-far-on = Copiar esta libreta
data-backup-far-plain = Esta libreta no tiene contraseña: quien entre en el servidor podrá leerla.
data-backup-far-sealed = Va cifrada, como la libreta.
data-backup-far-last = Última: { $date }
data-backup-far-none = Todavía no hay ninguna.
data-backup-far-now = Enviar una ahora
data-backup-far-now-btn = Enviar ahora
data-backup-far-sending = Enviando… { $pct } %
data-backup-far-stop = Dejar de usar
data-backup-far-stop-ask = ¿Dejar de usar este servidor?
data-backup-far-stop-detail = Las copias que ya tiene se quedan allí.
data-backup-far-here = Copias en el servidor
data-backup-far-others = { $count ->
    [one] Ver la de otra libreta
   *[other] Ver las de otras { $count } libretas
}
data-backup-far-others-hide = Ocultar las de otras libretas
data-backup-far-status = No se pudo copiar en el servidor
data-backup-far-err-address = Esa dirección no es válida.
data-backup-far-err-insecure = Fuera de tu red, la dirección tiene que empezar por https://
data-backup-far-err-password = Falta la contraseña del servidor. Vuelve a configurarlo.
data-backup-far-err-auth = El usuario o la contraseña no son correctos, o no puede escribir ahí.
data-backup-far-err-full = No queda espacio en el servidor.
data-backup-far-err-not-dav = Ahí no hay una carpeta WebDAV.
data-backup-far-err-server = El servidor ha fallado (código { $code }).
data-backup-far-err-cert = El certificado del servidor no es de confianza.
data-backup-far-err-offline = No se puede conectar con el servidor.
data-backup-far-err-denied = No hay permiso para escribir en esa carpeta.
data-backup-far-err-folder = La carpeta no está disponible.
