# Copias de seguridad: Ajustes, restaurar, papelera de libretas.

data-backup-every-integer = Escribe un número enteiro.
data-backup-every-range = Entre 5 minutos e 30 días.
data-backup-datetime = { $day } { $month } { $year }, { $time }
data-backup-size-bytes = { $count } bytes
data-backup-restored-name = { $name } (restaurada { $date })
data-backup-what-notebook = a libreta
data-backup-after-meeting = A copia farase cando remate a reunión.
data-backup-no-documents-choose = Non se atopa o cartafol Documentos deste equipo. Escolle un cartafol para as copias.
data-backup-folder-create-failed = Non se puido crear o cartafol { $folder }: { $error }
data-backup-folder-unavailable = O cartafol { $folder } non está dispoñible (un disco desconectado?).
data-backup-created = Copia creada: { $size }
data-backup-failed = Non se puido crear a copia. { $message }
data-backup-use-folder = Usar este cartafol
data-backup-restore-prompt = Restaurar
data-backup-already-restoring = Xa se está restaurando unha copia.
data-backup-nb-restored = «{ $name }» volve estar entre as túas libretas.
data-backup-nb-restore-failed = Non se puido restaurar «{ $name }»: { $error }
data-backup-nb-purged = «{ $name }» eliminouse definitivamente.
data-backup-nb-purge-failed = Non se puido eliminar «{ $name }»: { $error }
data-backup-meeting-running = Hai unha reunión en curso nesta libreta. Agarda a que remate.
data-backup-nb-trash-failed = Non se puido mover «{ $name }» á papeleira: { $error }
data-backup-folder-na = O cartafol non está dispoñible.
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
data-backup-cancelled = Copia cancelada. Non se gardou nada.
data-backup-intro = Unha copia é un só ficheiro .foliobackup con toda «{ $name }»: páxinas, historial e anexos. Se a libreta está cifrada, a copia tamén o está.
data-backup-frequency-detail = Faise unha copia { $every } se houbo cambios, e tamén ao pechar ou bloquear a libreta. Entre 5 minutos e 30 días.
data-backup-no-documents = Non se atopa o cartafol Documentos deste equipo.
data-backup-last = Última copia: { $date }, { $size }, en { $path }
data-backup-none-yet = Aínda non hai ningunha copia desta libreta.
data-backup-last-failed = A última copia fallou ({ $date }): { $message }
data-backup-encrypted-tag = cifrada
data-backup-trash-detail = As libretas eliminadas gárdanse { $days } días e logo elimínanse soas.
data-backup-status-running = Copia de seguranza { $pct } %
data-backup-purge-title = Eliminar «{ $name }» definitivamente?
data-backup-checking-detail = Compróbase cada ficheiro antes de tocar nada. { $pct } %
data-backup-fact-encrypted-yes = Si: ao abrila pedirá o contrasinal que tiña entón
data-backup-restored-subtitle = «{ $name }» xa está entre as túas libretas.
data-backup-trash-row = Eliminada o { $deleted } · borrarase o { $purge }
data-backup-trash-subtitle = As libretas eliminadas gárdanse aquí { $days } días; despois elimínanse soas.
data-backup-folder-gone = Este cartafol non está dispoñible agora (un disco desconectado?). As copias fallarán ata que volva ou escollas outro.
data-backup-change = Cambiar…
data-backup-open-folder = Abrir cartafol
data-backup-folder = Cartafol
data-backup-use-default = Usar o cartafol predeterminado
data-backup-auto-section = Copias automáticas
data-backup-auto = Facer copias automáticas
data-backup-auto-detail = Nunca durante unha reunión: agárdase a que remate.
data-backup-keep = Copias que se gardan
data-backup-same-disk = Unha copia no mesmo disco que Folio non te protexe se ese disco se estraga ou se perde o equipo. Escolle un cartafol noutro disco ou un cartafol sincronizado (OneDrive, Dropbox, iCloud…).
data-backup-now-row = Crear unha copia agora
data-backup-now-btn = Crear copia agora
data-backup-empty = Sen copias
data-backup-empty-detail = Aínda non hai copias desta libreta no cartafol escollido.
data-backup-restore = Restaurar…
data-backup-from-file = Restaurar desde un ficheiro
data-backup-from-file-detail = Calquera copia .foliobackup, desta ou doutra libreta. Sempre se crea unha libreta nova; non se sobrescribe nada.
data-backup-from-file-btn = Restaurar desde un ficheiro…
data-backup-now-section = Agora
data-backup-list-section = Copias desta libreta
data-backup-danger = Zona de perigo
data-backup-trash = Papeleira de libretas
data-backup-open-trash = Abrir papeleira
data-backup-delete-row = Eliminar esta libreta
data-backup-delete-row-detail = Vai á papeleira de libretas; podes restaurala durante 30 días.
data-backup-delete-btn = Eliminar libreta…
data-backup-section = Copias de seguranza
data-backup-status-failed = A última copia fallou
data-backup-status-folder = Cartafol de copias non dispoñible
data-backup-open-error = Non se puido abrir a libreta
data-backup-err-new = Nova libreta
data-backup-purge-confirm = Eliminar definitivamente
data-backup-checking-title = Comprobando a copia…
data-backup-confirm-title = Restaurar esta copia?
data-backup-confirm-sub = A copia está completa. Crearase unha libreta nova; non se sobrescribe ningunha.
data-backup-fact-notebook = Libreta
data-backup-fact-date = Copia do
data-backup-fact-size = Tamaño
data-backup-restore-as-new = Restaurar como libreta nova
data-backup-restoring = Restaurando…
data-backup-restored-title = Copia restaurada
data-backup-restored-encrypted = Está cifrada: ao abrila pedirache o contrasinal que tiña cando se fixo a copia.
data-backup-not-now = Agora non
data-backup-open-now = Abrila agora
data-backup-cannot-restore = Non se pode restaurar
data-backup-trash-empty = A papeleira está baleira.
data-backup-restore-short = Restaurar
data-backup-no-notebook = Non hai unha libreta aberta
data-backup-no-notebook-detail = Abre unha libreta para ver e crear as súas copias de seguranza.
data-backup-frequency = Frecuencia
data-backup-wait-meeting = Agarda a que remate a reunión
data-backup-full-checked = Copia completa, comprobada ao rematar
data-backup-purge-detail = Borraranse deste equipo a libreta, as súas páxinas e os seus anexos. Non se pode desfacer.
data-backup-fact-new = Libreta nova
data-backup-fact-encrypted = Cifrada
data-backup-keep-detail = { $count ->
        [one] Gárdase a última copia desta libreta; a máis antiga bórrase só despois de comprobar a nova.
       *[other] Gárdanse as últimas { $count } desta libreta; a máis antiga bórrase só despois de comprobar a nova.
    }
data-backup-far-section = Servidor ou NAS
data-backup-far-set = Copias nun servidor ou NAS
data-backup-far-set-detail = Con WebDAV ou nun cartafol de rede. Os ficheiros anexos só se envían unha vez.
data-backup-far-set-btn = Configurar…
data-backup-far-webdav = WebDAV
data-backup-far-address = Enderezo
data-backup-far-address-hint = nas.local:5005/copias
data-backup-far-user = Usuario
data-backup-far-password = Contrasinal
data-backup-far-choose = Escoller…
data-backup-far-no-folder = Ningún cartafol escollido
data-backup-far-connect = Conectar
data-backup-far-connecting = Probando…
data-backup-far-on = Copiar esta libreta
data-backup-far-plain = Esta libreta non ten contrasinal: quen entre no servidor poderá lela.
data-backup-far-sealed = Vai cifrada, como a libreta.
data-backup-far-last = Última: { $date }
data-backup-far-none = Aínda non hai ningunha.
data-backup-far-now = Enviar unha agora
data-backup-far-now-btn = Enviar agora
data-backup-far-sending = Enviando… { $pct } %
data-backup-far-stop = Deixar de usar
data-backup-far-stop-ask = Deixar de usar este servidor?
data-backup-far-stop-detail = As copias que xa ten quedan alí.
data-backup-far-here = Copias no servidor
data-backup-far-others = { $count ->
    [one] Ver a doutra libreta
   *[other] Ver as doutras { $count } libretas
}
data-backup-far-others-hide = Agochar as doutras libretas
data-backup-far-status = Non se puido copiar no servidor
data-backup-far-err-address = Ese enderezo non é válido.
data-backup-far-err-insecure = Fóra da túa rede, o enderezo ten que comezar por https://
data-backup-far-err-password = Falta o contrasinal do servidor. Volve configuralo.
data-backup-far-err-auth = O usuario ou o contrasinal non son correctos, ou non pode escribir aí.
data-backup-far-err-full = Non queda espazo no servidor.
data-backup-far-err-not-dav = Aí non hai un cartafol WebDAV.
data-backup-far-err-server = O servidor fallou (código { $code }).
data-backup-far-err-cert = O certificado do servidor non é de confianza.
data-backup-far-err-offline = Non se pode conectar co servidor.
data-backup-far-err-denied = Non hai permiso para escribir nese cartafol.
data-backup-far-err-folder = O cartafol non está dispoñible.
