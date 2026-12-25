# Folio Cloud: «Tus datos» en Ajustes › Folio Cloud › Cuenta (cambiar el correo, descargar los datos y borrar la cuenta).

cloud-yours-section = Tus datos
cloud-yours-looking = Mirando tu cuenta…

## Cambiar el correo
cloud-yours-email-title = Cambiar el correo
cloud-yours-email-sub = Ahora entras con { $email }.
cloud-yours-email-new = Correo nuevo
cloud-yours-email-done = Correo cambiado
# $new: el correo nuevo; $old: el anterior.
cloud-yours-email-done-sub = Entrarás con { $new }. Hemos avisado a { $old }.

## Descargar mis datos
cloud-yours-export-title = Descargar mis datos
cloud-yours-export-row-sub = Tus libretas y lo que el servidor sabe de ti.
cloud-yours-export-last = Última descarga: { $date }.
cloud-yours-export-open = Descargar…
cloud-yours-export-sub = Una carpeta con tus libretas y un resumen de tu cuenta.
cloud-yours-export-note = Cada libreta es una copia (.foliobackup) que se abre en cualquier Folio. Las cifradas siguen cifradas. Las que comparten contigo son de su dueño.
cloud-yours-export-encrypted = Con contraseña
cloud-yours-export-locked = Tiene contraseña: añádela antes a este equipo.
cloud-yours-export-choose = Elegir carpeta…
cloud-yours-export-here = Descargar aquí
# Nombre de la carpeta; $date: «2026-12-22 18-30-05».
cloud-yours-export-folder = Mis datos de Folio { $date }
# Nombre del fichero con lo que el servidor sabe de la cuenta.
cloud-yours-export-file = cuenta.json
cloud-yours-export-account = Tu cuenta
cloud-yours-export-done = Datos descargados
cloud-yours-export-some = Faltan libretas
cloud-yours-export-failed = No se han podido descargar: { $names }.
cloud-yours-export-behind = Puede que les falten los últimos cambios: { $names }.
cloud-yours-export-open-folder = Abrir la carpeta
cloud-yours-export-no-folder = No se puede escribir en esa carpeta.

## Borrar la cuenta
cloud-yours-delete-row-sub = Con 30 días para arrepentirte.
cloud-yours-delete-open = Borrar…
cloud-yours-delete-title = ¿Borrar la cuenta?
cloud-yours-delete-sub = Se borra el { $date }. Hasta entonces, entra otra vez para cancelarlo.
cloud-yours-delete-lost = { $count ->
    [0] Se pierde lo que hay en Folio Cloud.
    [one] Se pierde lo que hay en Folio Cloud: 1 libreta.
   *[other] Se pierde lo que hay en Folio Cloud: { $count } libretas.
}
cloud-yours-delete-out = Se cierra la sesión en todos tus equipos.
cloud-yours-delete-stay = Las libretas que ya están en tus equipos se quedan.
cloud-yours-delete-away = { $count ->
    [one] { $names } no está en este equipo.
   *[other] No están en este equipo: { $names }.
}
cloud-yours-delete-away-many = { $count } libretas no están en este equipo.
cloud-yours-delete-download = Descargar mis datos…
cloud-yours-delete-go = Borrar la cuenta
cloud-yours-shared-title = Antes, pasa lo que compartes
cloud-yours-shared-sub = Otras personas usan estas libretas. Necesitan otro propietario.

## Una cuenta que se va a borrar
cloud-yours-going = { $email } se borra el { $date }. Tus libretas siguen en este equipo.
cloud-yours-going-sub = Entra para cancelarlo.
cloud-yours-going-other = Otra cuenta
