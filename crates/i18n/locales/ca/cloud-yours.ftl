# Folio Cloud: «Tus datos» en Ajustes › Folio Cloud › Cuenta (cambiar el correo, descargar los datos y borrar la cuenta).

cloud-yours-section = Les teves dades
cloud-yours-looking = Mirant el teu compte…

## Cambiar el correo
cloud-yours-email-title = Canvia el correu
cloud-yours-email-sub = Ara entres amb { $email }.
cloud-yours-email-new = Correu nou
cloud-yours-email-done = Correu canviat
# $new: el correo nuevo; $old: el anterior.
cloud-yours-email-done-sub = Entraràs amb { $new }. Hem avisat { $old }.

## Descargar mis datos
cloud-yours-export-title = Baixa les meves dades
cloud-yours-export-row-sub = Les teves llibretes i el que el servidor sap de tu.
cloud-yours-export-last = Última baixada: { $date }.
cloud-yours-export-open = Baixa…
cloud-yours-export-sub = Una carpeta amb les llibretes i un resum del teu compte.
cloud-yours-export-note = Cada llibreta és una còpia (.foliobackup) que s'obre en qualsevol Folio. Les xifrades continuen xifrades. Les que comparteixen amb tu són del seu propietari.
cloud-yours-export-encrypted = Amb contrasenya
cloud-yours-export-locked = Té contrasenya: primer afegeix-la a aquest equip.
cloud-yours-export-choose = Tria la carpeta…
cloud-yours-export-here = Baixa aquí
# Nombre de la carpeta; $date: «2026-12-22 18-30-05».
cloud-yours-export-folder = Les meves dades de Folio { $date }
# Nombre del fichero con lo que el servidor sabe de la cuenta.
cloud-yours-export-file = compte.json
cloud-yours-export-account = El teu compte
cloud-yours-export-done = Dades baixades
cloud-yours-export-some = Falten llibretes
cloud-yours-export-failed = No s'han pogut baixar: { $names }.
cloud-yours-export-behind = Potser els falten els últims canvis: { $names }.
cloud-yours-export-open-folder = Obre la carpeta
cloud-yours-export-no-folder = No es pot escriure en aquesta carpeta.

## Borrar la cuenta
cloud-yours-delete-row-sub = Amb 30 dies per fer-te enrere.
cloud-yours-delete-open = Suprimeix…
cloud-yours-delete-title = Vols suprimir el compte?
cloud-yours-delete-sub = S'esborra el { $date }. Fins llavors, torna a entrar per cancel·lar-ho.
cloud-yours-delete-lost = { $count ->
    [0] Es perd el que hi ha a Folio Cloud.
    [one] Es perd el que hi ha a Folio Cloud: 1 llibreta.
   *[other] Es perd el que hi ha a Folio Cloud: { $count } llibretes.
}
cloud-yours-delete-out = Es tanca la sessió a tots els teus equips.
cloud-yours-delete-stay = Les llibretes que ja són als teus equips es queden.
cloud-yours-delete-away = { $count ->
    [one] { $names } no és en aquest equip.
   *[other] No són en aquest equip: { $names }.
}
cloud-yours-delete-away-many = { $count } llibretes no són en aquest equip.
cloud-yours-delete-download = Baixa les meves dades…
cloud-yours-delete-go = Suprimeix el compte
cloud-yours-shared-title = Abans, passa el que comparteixes
cloud-yours-shared-sub = Altres persones fan servir aquestes llibretes. Necessiten un altre propietari.

## Una cuenta que se va a borrar
cloud-yours-going = { $email } s'esborra el { $date }. Les llibretes continuen en aquest equip.
cloud-yours-going-sub = Entra per cancel·lar-ho.
cloud-yours-going-other = Un altre compte
