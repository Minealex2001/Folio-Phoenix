# Folio Cloud: crear la cuenta, entrar, recuperar el acceso y ayudar a otro equipo (`crates/app/src/cloud/account_dialog/`).

# $n: paso en el que se está; $total: cuántos hay.
cloud-acct-step = Paso { $n } de { $total }
cloud-acct-not-now = Agora non
cloud-acct-start-over = Comezar de novo

## Correo
cloud-acct-create-title = Crear conta
cloud-acct-create-sub = O teu correo identifica a conta. Non dá acceso ás túas notas.
cloud-acct-signin-title = Entrar en Folio Cloud
cloud-acct-signin-sub-email = Co teu correo.
cloud-acct-signin-sub = Coa túa passkey ou co teu correo.
cloud-acct-email = Correo
cloud-acct-email-hint = ti@correo.com
cloud-acct-use-passkey = Usar passkey
cloud-acct-away = Este ordenador non é meu
cloud-acct-away-detail = Ao pechar a lapela péchase a sesión e non queda nada aquí.
cloud-acct-away-failed = Non se puido baleirar este navegador. Borra os datos do sitio ao rematar.

## Código del correo
cloud-acct-code-title = Revisa o teu correo
# $email: a qué dirección se ha enviado.
cloud-acct-code-sub = Escribe o código que enviamos a { $email }.
cloud-acct-resend = Reenviar
# $time: lo que falta, «0:25».
cloud-acct-resend-in = Reenviar ({ $time })
cloud-acct-resent = Código enviado.
cloud-acct-change-email = Cambiar o correo
cloud-acct-checking = Comprobando…

## Contraseña de cifrado
cloud-acct-pw-title = Contrasinal de cifrado
cloud-acct-pw-sub = Abre as túas libretas nun equipo novo. É obrigatorio.
cloud-acct-pw-new-account = Este correo aínda non ten conta. Imos creala.
cloud-acct-pw = Contrasinal
cloud-acct-pw-min = Polo menos 10 caracteres
cloud-acct-pw-repeat = Repite o contrasinal
cloud-acct-pw-mismatch = Os dous contrasinais non coinciden.
cloud-acct-pw-warning = Folio non pode recuperar este contrasinal.

## Clave de recuperación
cloud-acct-key-title = A túa clave de recuperación
cloud-acct-key-sub = Gárdaa agora: non se volverá mostrar.
cloud-acct-key-saved = Xa a gardei
cloud-acct-key-note = Se perdes as passkeys, o contrasinal e esta clave, ninguén poderá ler o que hai na nube.
cloud-acct-key-skip = Seguir sen clave
# $name: el nombre del fichero.
cloud-acct-key-pdf-saved = PDF gardado: { $name }
cloud-acct-skip-title = Seguir sen clave de recuperación?
cloud-acct-skip-body = Se perdes as passkeys e o contrasinal de cifrado, ninguén poderá ler o que hai na nube: nin ti, nin Folio.
cloud-acct-skip-later = Podes creala máis tarde en Axustes › Folio Cloud › Seguranza.
cloud-acct-skip-back = Volver e gardala
cloud-acct-creating = Creando a conta
cloud-acct-creating-keys = Xerando as claves neste equipo…

## Passkey
cloud-acct-passkey-title = Crea unha passkey
cloud-acct-passkey-sub = Con ela entrarás sen escribir nada.
cloud-acct-passkey-create = Crear passkey
cloud-acct-passkey-created = Passkey creada.
cloud-acct-passkey-no-keys = Non abre as túas claves noutros equipos: alí usarás o contrasinal de cifrado.
cloud-acct-passkey-use-title = Usa a túa passkey
cloud-acct-passkey-with-code = Código ao correo
cloud-acct-passkey-system = Segue na xanela do sistema.
cloud-acct-passkey-browser = Segue no navegador.
cloud-acct-passkey-reopen = Abrir de novo
cloud-acct-passkey-in-browser = Probar no navegador

## Cuenta creada, sesión abierta
cloud-acct-created = Conta creada
cloud-acct-created-sync = Sincronizar a libreta aberta?
cloud-acct-created-sync-go = Sincronizar
cloud-acct-ready = Listo
cloud-acct-ready-sub = Este equipo xa ten as túas claves.
cloud-acct-see-notebooks = Ver as miñas libretas

## Abrir las claves
cloud-acct-open-title = Abre as túas claves
cloud-acct-open-sub = Co teu contrasinal de cifrado.
cloud-acct-open-sub-key = Coa túa clave de recuperación.
cloud-acct-open-sub-passkey = A túa passkey non pode abrilas neste equipo.
cloud-acct-open-sub-exists = Este correo xa ten conta. Entra co teu contrasinal de cifrado.
cloud-acct-cant = Non podes entrar?
cloud-acct-rec = Clave de recuperación
cloud-acct-rec-hint = 8 grupos de 4 caracteres.
cloud-acct-device = Usar un equipo con sesión
cloud-acct-device-hint = Dáche un código para este.
cloud-acct-device-sub = Pide o código no teu outro equipo.
cloud-acct-device-waiting = Agardando polo código…
cloud-acct-device-shown = O teu outro equipo xa mostra o código.
cloud-acct-device-code = Código
cloud-acct-device-again = Pedir outro código
cloud-acct-newpw-title = Escolle un contrasinal novo
cloud-acct-newpw-sub = Substitúe o que tiñas.
cloud-acct-save-pw = Gardar contrasinal

## Ayudar a otro equipo
cloud-acct-help-toast = Un equipo novo quere entrar
cloud-acct-help-show = Mostrar código
cloud-acct-help-sub = Escribe este código nel. Se non o pediches ti, cancela.
cloud-acct-help-code = CÓDIGO
# $time: «4:59».
cloud-acct-help-left = Caduca en { $time }
cloud-acct-help-preparing = Preparando o código…
cloud-acct-help-done = O equipo novo xa ten as túas claves.
cloud-acct-help-over = O equipo novo non entrou

## Diálogos de Ajustes
cloud-acct-confirm-title = Confirma o teu contrasinal
cloud-acct-confirm-sub = O contrasinal de cifrado da túa conta.
cloud-acct-confirm-go = Confirmar
cloud-acct-change-title = Cambiar contrasinal de cifrado
cloud-acct-change-sub = As túas passkeys e a clave de recuperación seguen valendo.
cloud-acct-change-current = Contrasinal actual
cloud-acct-change-new = Contrasinal novo
cloud-acct-change-same = O novo debe ser distinto do actual.
cloud-acct-changed = Contrasinal cambiado
cloud-acct-newkey-title = Xerar unha clave nova
cloud-acct-newkey-sub = A clave actual deixará de valer.
cloud-acct-newkey-go = Xerar
cloud-acct-addpk-title = Engadir unha passkey

## Errores
cloud-acct-err-offline = Non se pode conectar co servidor.
cloud-acct-err-server = O servidor fallou. Téntao de novo.
cloud-acct-err-license = Este servidor está parado: fáltalle a licenza. Avisa a quen o administra.
cloud-acct-err-refused = O servidor non o aceptou.
cloud-acct-err-session = A sesión caducou. Volve entrar.
cloud-acct-err-other = Non se puido completar.
cloud-acct-err-code = Código incorrecto.
cloud-acct-err-code-gone = Ese código xa non vale. Pide outro.
cloud-acct-err-password = Contrasinal incorrecto.
cloud-acct-err-password-left = { $count ->
    [one] Contrasinal incorrecto. Queda un intento.
   *[other] Contrasinal incorrecto. Quedan { $count } intentos.
}
cloud-acct-err-password-last = Contrasinal incorrecto. Agarda uns minutos para probar outra vez.
cloud-acct-err-space = Non queda espazo na nube.
cloud-acct-err-not-folio = Ese servidor non é de Folio Cloud.
cloud-acct-err-recovery = Esa clave non é correcta.
# $time: «14:59».
cloud-acct-err-locked = Demasiados intentos. Agarda { $time }.
cloud-acct-err-exists = Este correo xa ten conta.
cloud-acct-err-no-account = Este correo non ten conta.
cloud-acct-err-notebook-password = Esta libreta ten o seu propio contrasinal.
cloud-acct-err-confirm = Confirma antes o teu contrasinal.
cloud-acct-err-cannot-take = Esa persoa non pode quedar coa libreta: non ten sitio ou a súa conta non está activa.
cloud-acct-err-passkey-cancelled = Non se usou ningunha passkey.
cloud-acct-err-passkey-there = Este equipo xa ten unha passkey da túa conta.
cloud-acct-err-passkey-refused = O servidor non recoñece esa passkey.
cloud-acct-err-passkey-expired = Acabou o tempo. Téntao de novo.
cloud-acct-err-passkey-failed = A xanela do sistema fallou.
cloud-acct-err-passkey-many = A túa conta non admite máis passkeys.
cloud-acct-err-passkey-off = Este servidor non ten passkeys.
cloud-acct-err-browser = Non se puido abrir o navegador.
cloud-acct-err-link-bad = Iso non é un código.
cloud-acct-err-link-wrong = Código incorrecto.
cloud-acct-err-link-exhausted = Demasiados códigos incorrectos.
cloud-acct-err-link-expired = O código caducou.
cloud-acct-err-link-cancelled = Cancelouse nun dos dous equipos.
cloud-acct-err-link-taken = Outro equipo xa está mostrando o seu código.
cloud-acct-err-link-tampered = Alguén alterou as mensaxes entre os dous equipos. Detívose.

## Una cuenta que se está borrando
cloud-acct-going-title = A túa conta vaise eliminar
cloud-acct-going-sub = O { $date } elimínase { $email } co que hai na nube.
cloud-acct-going-note = Se a conservas, non se perde nada. Nos teus outros equipos terás que entrar outra vez.
cloud-acct-going-let = Deixar que se elimine
cloud-acct-going-keep = Conservar a conta
cloud-acct-going-kept = A túa conta segue aquí
cloud-acct-err-taken = Ese correo xa ten outra conta.
cloud-acct-err-shares = Antes hai que pasar a outra persoa as libretas que compartes.
cloud-acct-err-deleting = A túa conta elimínase o { $date }. Entra co teu contrasinal para conservala.

## Hoja de la clave en PDF (la de la cuenta; la de una libreta está en data-security.ftl)
cloud-acct-pdf-file = Folio Cloud
cloud-acct-pdf-heading = CONTA DE FOLIO CLOUD
cloud-acct-pdf-created = Creada o { $date }
cloud-acct-pdf-lede-1 = Esta clave abre a túa conta se esqueces o contrasinal de cifrado. Folio non garda unha
cloud-acct-pdf-lede-2 = copia lexible, así que esta folla é a única que existe.
cloud-acct-pdf-step1-1 = Entra co teu correo e, en
cloud-acct-pdf-step1-2 = «Abre as túas claves», escolle
cloud-acct-pdf-step1-3 = «Non podes entrar?».
cloud-acct-pdf-step3-1 = Folio abre a conta e pídeche
cloud-acct-pdf-step3-2 = escoller un contrasinal novo.
cloud-acct-pdf-warn-1 = Quen teña esta folla e o teu correo pode abrir a túa conta. Gárdaa como gardarías a chave
cloud-acct-paste-code = Pegar código
