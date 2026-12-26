# Folio Cloud: crear la cuenta, entrar, recuperar el acceso y ayudar a otro equipo (`crates/app/src/cloud/account_dialog/`).

# $n: paso en el que se está; $total: cuántos hay.
cloud-acct-step = Pas { $n } de { $total }
cloud-acct-not-now = Ara no
cloud-acct-start-over = Torna a començar

## Correo
cloud-acct-create-title = Crea un compte
cloud-acct-create-sub = El teu correu identifica el compte. No dona accés a les notes.
cloud-acct-signin-title = Entra a Folio Cloud
cloud-acct-signin-sub-email = Amb el teu correu.
cloud-acct-signin-sub = Amb la passkey o amb el correu.
cloud-acct-email = Correu
cloud-acct-email-hint = tu@correu.com
cloud-acct-use-passkey = Usa la passkey
cloud-acct-away = Aquest ordinador no és meu
cloud-acct-away-detail = En tancar la pestanya es tanca la sessió i no queda res aquí.
cloud-acct-away-failed = No s'ha pogut buidar aquest navegador. Esborra les dades del lloc en acabar.

## Código del correo
cloud-acct-code-title = Revisa el correu
# $email: a qué dirección se ha enviado.
cloud-acct-code-sub = Escriu el codi que hem enviat a { $email }.
cloud-acct-resend = Reenvia
# $time: lo que falta, «0:25».
cloud-acct-resend-in = Reenvia ({ $time })
cloud-acct-resent = Codi enviat.
cloud-acct-change-email = Canvia el correu
cloud-acct-checking = S'està comprovant…

## Contraseña de cifrado
cloud-acct-pw-title = Contrasenya de xifratge
cloud-acct-pw-sub = Obre les llibretes en un equip nou. És obligatòria.
cloud-acct-pw-new-account = Aquest correu encara no té compte. El crearem.
cloud-acct-pw = Contrasenya
cloud-acct-pw-min = Almenys 10 caràcters
cloud-acct-pw-repeat = Repeteix la contrasenya
cloud-acct-pw-mismatch = Les dues contrasenyes no coincideixen.
cloud-acct-pw-warning = Folio no pot recuperar aquesta contrasenya.

## Clave de recuperación
cloud-acct-key-title = La teva clau de recuperació
cloud-acct-key-sub = Desa-la ara: no es tornarà a mostrar.
cloud-acct-key-saved = L'he desada
cloud-acct-key-note = Si perds les passkeys, la contrasenya i aquesta clau, ningú podrà llegir el que hi ha al núvol.
cloud-acct-key-skip = Continua sense clau
# $name: el nombre del fichero.
cloud-acct-key-pdf-saved = PDF desat: { $name }
cloud-acct-skip-title = Vols continuar sense clau de recuperació?
cloud-acct-skip-body = Si perds les passkeys i la contrasenya de xifratge, ningú podrà llegir el que hi ha al núvol: ni tu ni Folio.
cloud-acct-skip-later = Pots crear-la més tard a Configuració › Folio Cloud › Seguretat.
cloud-acct-skip-back = Torna i desa-la
cloud-acct-creating = S'està creant el compte
cloud-acct-creating-keys = S'estan generant les claus en aquest equip…

## Passkey
cloud-acct-passkey-title = Crea una passkey
cloud-acct-passkey-sub = Amb ella entraràs sense escriure res.
cloud-acct-passkey-create = Crea la passkey
cloud-acct-passkey-created = Passkey creada.
cloud-acct-passkey-no-keys = No obre les claus en altres equips: allà faràs servir la contrasenya de xifratge.
cloud-acct-passkey-use-title = Usa la passkey
cloud-acct-passkey-with-code = Codi al correu
cloud-acct-passkey-system = Continua a la finestra del sistema.
cloud-acct-passkey-browser = Continua al navegador.
cloud-acct-passkey-reopen = Torna a obrir
cloud-acct-passkey-in-browser = Prova al navegador

## Cuenta creada, sesión abierta
cloud-acct-created = Compte creat
cloud-acct-created-sync = Vols sincronitzar la llibreta oberta?
cloud-acct-created-sync-go = Sincronitza
cloud-acct-ready = Fet
cloud-acct-ready-sub = Aquest equip ja té les teves claus.
cloud-acct-see-notebooks = Mostra les llibretes

## Abrir las claves
cloud-acct-open-title = Obre les teves claus
cloud-acct-open-sub = Amb la contrasenya de xifratge.
cloud-acct-open-sub-key = Amb la clau de recuperació.
cloud-acct-open-sub-passkey = La passkey no les pot obrir en aquest equip.
cloud-acct-open-sub-exists = Aquest correu ja té compte. Entra amb la contrasenya de xifratge.
cloud-acct-cant = No pots entrar?
cloud-acct-rec = Clau de recuperació
cloud-acct-rec-hint = 8 grups de 4 caràcters.
cloud-acct-device = Usa un equip amb sessió
cloud-acct-device-hint = Et dona un codi per a aquest.
cloud-acct-device-sub = Demana el codi a l'altre equip.
cloud-acct-device-waiting = S'està esperant el codi…
cloud-acct-device-shown = L'altre equip ja mostra el codi.
cloud-acct-device-code = Codi
cloud-acct-device-again = Demana un altre codi
cloud-acct-newpw-title = Tria una contrasenya nova
cloud-acct-newpw-sub = Substitueix la que tenies.
cloud-acct-save-pw = Desa la contrasenya

## Ayudar a otro equipo
cloud-acct-help-toast = Un equip nou vol entrar
cloud-acct-help-show = Mostra el codi
cloud-acct-help-sub = Escriu aquest codi en ell. Si no ho has demanat tu, cancel·la.
cloud-acct-help-code = CODI
# $time: «4:59».
cloud-acct-help-left = Caduca d'aquí a { $time }
cloud-acct-help-preparing = S'està preparant el codi…
cloud-acct-help-done = L'equip nou ja té les teves claus.
cloud-acct-help-over = L'equip nou no ha entrat

## Diálogos de Ajustes
cloud-acct-confirm-title = Confirma la contrasenya
cloud-acct-confirm-sub = La contrasenya de xifratge del compte.
cloud-acct-confirm-go = Confirma
cloud-acct-change-title = Canvia la contrasenya de xifratge
cloud-acct-change-sub = Les passkeys i la clau de recuperació continuen valent.
cloud-acct-change-current = Contrasenya actual
cloud-acct-change-new = Contrasenya nova
cloud-acct-change-same = La nova ha de ser diferent de l'actual.
cloud-acct-changed = Contrasenya canviada
cloud-acct-newkey-title = Genera una clau nova
cloud-acct-newkey-sub = La clau actual deixarà de valer.
cloud-acct-newkey-go = Genera
cloud-acct-addpk-title = Afegeix una passkey

## Errores
cloud-acct-err-offline = No es pot connectar amb el servidor.
cloud-acct-err-server = El servidor ha fallat. Torna-ho a provar.
cloud-acct-err-license = Aquest servidor està aturat: li falta la llicència. Avisa qui l'administra.
cloud-acct-err-refused = El servidor no ho ha acceptat.
cloud-acct-err-session = La sessió ha caducat. Torna a entrar.
cloud-acct-err-other = No s'ha pogut completar.
cloud-acct-err-code = Codi incorrecte.
cloud-acct-err-code-gone = Aquest codi ja no val. Demana'n un altre.
cloud-acct-err-password = Contrasenya incorrecta.
cloud-acct-err-password-left = { $count ->
    [one] Contrasenya incorrecta. Queda un intent.
   *[other] Contrasenya incorrecta. Queden { $count } intents.
}
cloud-acct-err-password-last = Contrasenya incorrecta. Espera uns minuts per tornar-ho a provar.
cloud-acct-err-space = No queda espai al núvol.
cloud-acct-err-not-folio = Aquest servidor no és de Folio Cloud.
cloud-acct-err-recovery = Aquesta clau no és correcta.
# $time: «14:59».
cloud-acct-err-locked = Massa intents. Espera { $time }.
cloud-acct-err-exists = Aquest correu ja té compte.
cloud-acct-err-no-account = Aquest correu no té compte.
cloud-acct-err-notebook-password = Aquesta llibreta té contrasenya pròpia.
cloud-acct-err-confirm = Confirma abans la contrasenya.
cloud-acct-err-cannot-take = Aquesta persona no es pot quedar la llibreta: no té lloc o el compte no està actiu.
cloud-acct-err-passkey-cancelled = No s'ha fet servir cap passkey.
cloud-acct-err-passkey-there = Aquest equip ja té una passkey del teu compte.
cloud-acct-err-passkey-refused = El servidor no reconeix aquesta passkey.
cloud-acct-err-passkey-expired = S'ha acabat el temps. Torna-ho a provar.
cloud-acct-err-passkey-failed = La finestra del sistema ha fallat.
cloud-acct-err-passkey-many = El compte no admet més passkeys.
cloud-acct-err-passkey-off = Aquest servidor no té passkeys.
cloud-acct-err-browser = No s'ha pogut obrir el navegador.
cloud-acct-err-link-bad = Això no és un codi.
cloud-acct-err-link-wrong = Codi incorrecte.
cloud-acct-err-link-exhausted = Massa codis incorrectes.
cloud-acct-err-link-expired = El codi ha caducat.
cloud-acct-err-link-cancelled = S'ha cancel·lat en un dels dos equips.
cloud-acct-err-link-taken = Un altre equip ja està mostrant el seu codi.
cloud-acct-err-link-tampered = Algú ha alterat els missatges entre els dos equips. S'ha aturat.

## Una cuenta que se está borrando
cloud-acct-going-title = El compte s'esborrarà
cloud-acct-going-sub = El { $date } s'esborra { $email } amb el que hi ha al núvol.
cloud-acct-going-note = Si el conserves, no es perd res. Als altres equips hauràs de tornar a entrar.
cloud-acct-going-let = Deixa que s'esborri
cloud-acct-going-keep = Conserva el compte
cloud-acct-going-kept = El compte continua aquí
cloud-acct-err-taken = Aquest correu ja té un altre compte.
cloud-acct-err-shares = Abans cal passar a una altra persona les llibretes que comparteixes.
cloud-acct-err-deleting = El compte s'esborra el { $date }. Entra amb la contrasenya per conservar-lo.

## Hoja de la clave en PDF (la de la cuenta; la de una libreta está en data-security.ftl)
cloud-acct-pdf-file = Folio Cloud
cloud-acct-pdf-heading = COMPTE DE FOLIO CLOUD
cloud-acct-pdf-created = Creat el { $date }
cloud-acct-pdf-lede-1 = Aquesta clau obre el compte si oblides la contrasenya de xifratge. Folio no en desa
cloud-acct-pdf-lede-2 = cap còpia llegible, així que aquest full és l'únic que existeix.
cloud-acct-pdf-step1-1 = Entra amb el correu i, a
cloud-acct-pdf-step1-2 = «Obre les teves claus», tria
cloud-acct-pdf-step1-3 = «No pots entrar?».
cloud-acct-pdf-step3-1 = Folio obre el compte i et demana
cloud-acct-pdf-step3-2 = que triïs una contrasenya nova.
cloud-acct-pdf-warn-1 = Qui tingui aquest full i el teu correu pot obrir el compte. Desa'l com desaries la clau
cloud-acct-paste-code = Enganxa el codi
