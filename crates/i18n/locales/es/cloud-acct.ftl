# Folio Cloud: crear la cuenta, entrar, recuperar el acceso y ayudar a otro equipo (`crates/app/src/cloud/account_dialog/`).

# $n: paso en el que se está; $total: cuántos hay.
cloud-acct-step = Paso { $n } de { $total }
cloud-acct-not-now = Ahora no
cloud-acct-start-over = Empezar de nuevo

## Correo
cloud-acct-create-title = Crear cuenta
cloud-acct-create-sub = Tu correo identifica la cuenta. No da acceso a tus notas.
cloud-acct-signin-title = Entrar en Folio Cloud
cloud-acct-signin-sub-email = Con tu correo.
cloud-acct-signin-sub = Con tu passkey o con tu correo.
cloud-acct-email = Correo
cloud-acct-email-hint = tu@correo.com
cloud-acct-use-passkey = Usar passkey
cloud-acct-away = Este ordenador no es mío
cloud-acct-away-detail = Al cerrar la pestaña se cierra la sesión y no queda nada aquí.
cloud-acct-away-failed = No se ha podido vaciar este navegador. Borra los datos del sitio al terminar.

## Código del correo
cloud-acct-code-title = Revisa tu correo
# $email: a qué dirección se ha enviado.
cloud-acct-code-sub = Escribe el código que hemos enviado a { $email }.
cloud-acct-resend = Reenviar
# $time: lo que falta, «0:25».
cloud-acct-resend-in = Reenviar ({ $time })
cloud-acct-resent = Código enviado.
cloud-acct-change-email = Cambiar el correo
cloud-acct-checking = Comprobando…

## Contraseña de cifrado
cloud-acct-pw-title = Contraseña de cifrado
cloud-acct-pw-sub = Abre tus libretas en un equipo nuevo. Es obligatoria.
cloud-acct-pw-new-account = Este correo aún no tiene cuenta. Vamos a crearla.
cloud-acct-pw = Contraseña
cloud-acct-pw-min = Al menos 10 caracteres
cloud-acct-pw-repeat = Repite la contraseña
cloud-acct-pw-mismatch = Las dos contraseñas no coinciden.
cloud-acct-pw-warning = Folio no puede recuperar esta contraseña.

## Clave de recuperación
cloud-acct-key-title = Tu clave de recuperación
cloud-acct-key-sub = Guárdala ahora: no volverá a mostrarse.
cloud-acct-key-saved = La he guardado
cloud-acct-key-note = Si pierdes las passkeys, la contraseña y esta clave, nadie podrá leer lo que hay en la nube.
cloud-acct-key-skip = Seguir sin clave
# $name: el nombre del fichero.
cloud-acct-key-pdf-saved = PDF guardado: { $name }
cloud-acct-skip-title = ¿Seguir sin clave de recuperación?
cloud-acct-skip-body = Si pierdes las passkeys y la contraseña de cifrado, nadie podrá leer lo que hay en la nube: ni tú, ni Folio.
cloud-acct-skip-later = Puedes crearla más tarde en Ajustes › Folio Cloud › Seguridad.
cloud-acct-skip-back = Volver y guardarla
cloud-acct-creating = Creando la cuenta
cloud-acct-creating-keys = Generando las claves en este equipo…

## Passkey
cloud-acct-passkey-title = Crea una passkey
cloud-acct-passkey-sub = Con ella entrarás sin escribir nada.
cloud-acct-passkey-create = Crear passkey
cloud-acct-passkey-created = Passkey creada.
cloud-acct-passkey-no-keys = No abre tus claves en otros equipos: ahí usarás la contraseña de cifrado.
cloud-acct-passkey-use-title = Usa tu passkey
cloud-acct-passkey-with-code = Código al correo
cloud-acct-passkey-system = Sigue en la ventana del sistema.
cloud-acct-passkey-browser = Sigue en el navegador.
cloud-acct-passkey-reopen = Abrir de nuevo
cloud-acct-passkey-in-browser = Probar en el navegador

## Cuenta creada, sesión abierta
cloud-acct-created = Cuenta creada
cloud-acct-created-sync = ¿Sincronizar la libreta abierta?
cloud-acct-created-sync-go = Sincronizar
cloud-acct-ready = Listo
cloud-acct-ready-sub = Este equipo ya tiene tus claves.
cloud-acct-see-notebooks = Ver mis libretas

## Abrir las claves
cloud-acct-open-title = Abre tus claves
cloud-acct-open-sub = Con tu contraseña de cifrado.
cloud-acct-open-sub-key = Con tu clave de recuperación.
cloud-acct-open-sub-passkey = Tu passkey no puede abrirlas en este equipo.
cloud-acct-open-sub-exists = Este correo ya tiene cuenta. Entra con tu contraseña de cifrado.
cloud-acct-cant = ¿No puedes entrar?
cloud-acct-rec = Clave de recuperación
cloud-acct-rec-hint = 8 grupos de 4 caracteres.
cloud-acct-device = Usar un equipo con sesión
cloud-acct-device-hint = Te da un código para este.
cloud-acct-device-sub = Pide el código en tu otro equipo.
cloud-acct-device-waiting = Esperando el código…
cloud-acct-device-shown = Tu otro equipo ya muestra el código.
cloud-acct-device-code = Código
cloud-acct-device-again = Pedir otro código
cloud-acct-newpw-title = Elige una contraseña nueva
cloud-acct-newpw-sub = Sustituye a la que tenías.
cloud-acct-save-pw = Guardar contraseña

## Ayudar a otro equipo
cloud-acct-help-toast = Un equipo nuevo quiere entrar
cloud-acct-help-show = Mostrar código
cloud-acct-help-sub = Escribe este código en él. Si no lo has pedido tú, cancela.
cloud-acct-help-code = CÓDIGO
# $time: «4:59».
cloud-acct-help-left = Caduca en { $time }
cloud-acct-help-preparing = Preparando el código…
cloud-acct-help-done = El equipo nuevo ya tiene tus claves.
cloud-acct-help-over = El equipo nuevo no ha entrado

## Diálogos de Ajustes
cloud-acct-confirm-title = Confirma tu contraseña
cloud-acct-confirm-sub = La contraseña de cifrado de tu cuenta.
cloud-acct-confirm-go = Confirmar
cloud-acct-change-title = Cambiar contraseña de cifrado
cloud-acct-change-sub = Tus passkeys y la clave de recuperación siguen valiendo.
cloud-acct-change-current = Contraseña actual
cloud-acct-change-new = Contraseña nueva
cloud-acct-change-same = La nueva debe ser distinta de la actual.
cloud-acct-changed = Contraseña cambiada
cloud-acct-newkey-title = Generar una clave nueva
cloud-acct-newkey-sub = La clave actual dejará de valer.
cloud-acct-newkey-go = Generar
cloud-acct-addpk-title = Añadir una passkey

## Errores
cloud-acct-err-offline = No se puede conectar con el servidor.
cloud-acct-err-server = El servidor ha fallado. Prueba de nuevo.
cloud-acct-err-license = Este servidor está parado: le falta su licencia. Avisa a quien lo administra.
cloud-acct-err-refused = El servidor no lo ha aceptado.
cloud-acct-err-session = La sesión ha caducado. Vuelve a entrar.
cloud-acct-err-other = No se ha podido completar.
cloud-acct-err-code = Código incorrecto.
cloud-acct-err-code-gone = Ese código ya no vale. Pide otro.
cloud-acct-err-password = Contraseña incorrecta.
cloud-acct-err-password-left = { $count ->
    [one] Contraseña incorrecta. Queda un intento.
   *[other] Contraseña incorrecta. Quedan { $count } intentos.
}
cloud-acct-err-password-last = Contraseña incorrecta. Espera unos minutos para probar otra vez.
cloud-acct-err-space = No queda espacio en la nube.
cloud-acct-err-not-folio = Ese servidor no es de Folio Cloud.
cloud-acct-err-recovery = Esa clave no es correcta.
# $time: «14:59».
cloud-acct-err-locked = Demasiados intentos. Espera { $time }.
cloud-acct-err-exists = Este correo ya tiene cuenta.
cloud-acct-err-no-account = Este correo no tiene cuenta.
cloud-acct-err-notebook-password = Esta libreta tiene su propia contraseña.
cloud-acct-err-confirm = Confirma antes tu contraseña.
cloud-acct-err-cannot-take = Esa persona no puede quedarse la libreta: no tiene sitio o su cuenta no está activa.
cloud-acct-err-passkey-cancelled = No se ha usado ninguna passkey.
cloud-acct-err-passkey-there = Este equipo ya tiene una passkey de tu cuenta.
cloud-acct-err-passkey-refused = El servidor no reconoce esa passkey.
cloud-acct-err-passkey-expired = Se ha acabado el tiempo. Prueba de nuevo.
cloud-acct-err-passkey-failed = La ventana del sistema ha fallado.
cloud-acct-err-passkey-many = Tu cuenta no admite más passkeys.
cloud-acct-err-passkey-off = Este servidor no tiene passkeys.
cloud-acct-err-browser = No se ha podido abrir el navegador.
cloud-acct-err-link-bad = Eso no es un código.
cloud-acct-err-link-wrong = Código incorrecto.
cloud-acct-err-link-exhausted = Demasiados códigos incorrectos.
cloud-acct-err-link-expired = El código ha caducado.
cloud-acct-err-link-cancelled = Se ha cancelado en uno de los dos equipos.
cloud-acct-err-link-taken = Otro equipo ya está mostrando su código.
cloud-acct-err-link-tampered = Alguien ha alterado los mensajes entre los dos equipos. Se ha parado.

## Una cuenta que se está borrando
cloud-acct-going-title = Tu cuenta se va a borrar
cloud-acct-going-sub = El { $date } se borra { $email } con lo que hay en la nube.
cloud-acct-going-note = Si la conservas, no se pierde nada. En tus otros equipos tendrás que entrar otra vez.
cloud-acct-going-let = Dejar que se borre
cloud-acct-going-keep = Conservar la cuenta
cloud-acct-going-kept = Tu cuenta sigue aquí
cloud-acct-err-taken = Ese correo ya tiene otra cuenta.
cloud-acct-err-shares = Antes hay que pasar a otra persona las libretas que compartes.
cloud-acct-err-deleting = Tu cuenta se borra el { $date }. Entra con tu contraseña para conservarla.

## Hoja de la clave en PDF (la de la cuenta; la de una libreta está en data-security.ftl)
cloud-acct-pdf-file = Folio Cloud
cloud-acct-pdf-heading = CUENTA DE FOLIO CLOUD
cloud-acct-pdf-created = Creada el { $date }
cloud-acct-pdf-lede-1 = Esta clave abre tu cuenta si olvidas la contraseña de cifrado. Folio no guarda una
cloud-acct-pdf-lede-2 = copia legible, así que esta hoja es la única que existe.
cloud-acct-pdf-step1-1 = Entra con tu correo y, en
cloud-acct-pdf-step1-2 = «Abre tus claves», elige
cloud-acct-pdf-step1-3 = «¿No puedes entrar?».
cloud-acct-pdf-step3-1 = Folio abre la cuenta y te pide
cloud-acct-pdf-step3-2 = elegir una contraseña nueva.
cloud-acct-pdf-warn-1 = Quien tenga esta hoja y tu correo puede abrir tu cuenta. Guárdala como guardarías la llave
cloud-acct-paste-code = Pegar código
