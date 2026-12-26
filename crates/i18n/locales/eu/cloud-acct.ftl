# Folio Cloud: crear la cuenta, entrar, recuperar el acceso y ayudar a otro equipo (`crates/app/src/cloud/account_dialog/`).

# $n: paso en el que se está; $total: cuántos hay.
cloud-acct-step = Urratsa: { $n }/{ $total }
cloud-acct-not-now = Orain ez
cloud-acct-start-over = Hasieratik hasi

## Correo
cloud-acct-create-title = Kontua sortu
cloud-acct-create-sub = Zure postak kontua identifikatzen du. Ez du zure oharretarako sarbiderik ematen.
cloud-acct-signin-title = Sartu Folio Cloud-en
cloud-acct-signin-sub-email = Zure postarekin.
cloud-acct-signin-sub = Zure passkeyarekin edo zure postarekin.
cloud-acct-email = Posta
cloud-acct-email-hint = zu@posta.com
cloud-acct-use-passkey = Passkeya erabili
cloud-acct-away = Ordenagailu hau ez da nirea
cloud-acct-away-detail = Fitxa ixtean saioa ixten da eta ez da ezer geratzen hemen.
cloud-acct-away-failed = Ezin izan da nabigatzaile hau hustu. Ezabatu gunearen datuak amaitzean.

## Código del correo
cloud-acct-code-title = Begiratu zure posta
# $email: a qué dirección se ha enviado.
cloud-acct-code-sub = Idatzi helbide honetara bidali dugun kodea: { $email }.
cloud-acct-resend = Berriro bidali
# $time: lo que falta, «0:25».
cloud-acct-resend-in = Berriro bidali ({ $time })
cloud-acct-resent = Kodea bidalita.
cloud-acct-change-email = Posta aldatu
cloud-acct-checking = Egiaztatzen…

## Contraseña de cifrado
cloud-acct-pw-title = Enkriptatze-pasahitza
cloud-acct-pw-sub = Zure koadernoak ordenagailu berri batean irekitzen ditu. Nahitaezkoa da.
cloud-acct-pw-new-account = Posta honek ez du konturik oraindik. Sortuko dugu.
cloud-acct-pw = Pasahitza
cloud-acct-pw-min = Gutxienez 10 karaktere
cloud-acct-pw-repeat = Errepikatu pasahitza
cloud-acct-pw-mismatch = Bi pasahitzak ez datoz bat.
cloud-acct-pw-warning = Foliok ezin du pasahitz hau berreskuratu.

## Clave de recuperación
cloud-acct-key-title = Zure berreskuratze-gakoa
cloud-acct-key-sub = Gorde orain: ez da berriro erakutsiko.
cloud-acct-key-saved = Gorde dut
cloud-acct-key-note = Passkeyak, pasahitza eta gako hau galtzen badituzu, inork ezin izango du hodeian dagoena irakurri.
cloud-acct-key-skip = Gakorik gabe jarraitu
# $name: el nombre del fichero.
cloud-acct-key-pdf-saved = PDFa gordeta: { $name }
cloud-acct-skip-title = Berreskuratze-gakorik gabe jarraitu?
cloud-acct-skip-body = Passkeyak eta enkriptatze-pasahitza galtzen badituzu, inork ezin izango du hodeian dagoena irakurri: ez zuk, ez Foliok.
cloud-acct-skip-later = Geroago sor dezakezu hemen: Ezarpenak › Folio Cloud › Segurtasuna.
cloud-acct-skip-back = Itzuli eta gorde
cloud-acct-creating = Kontua sortzen
cloud-acct-creating-keys = Gakoak ordenagailu honetan sortzen…

## Passkey
cloud-acct-passkey-title = Sortu passkey bat
cloud-acct-passkey-sub = Harekin ezer idatzi gabe sartuko zara.
cloud-acct-passkey-create = Passkeya sortu
cloud-acct-passkey-created = Passkeya sortuta.
cloud-acct-passkey-no-keys = Ez ditu zure gakoak beste ordenagailuetan irekitzen: han enkriptatze-pasahitza erabiliko duzu.
cloud-acct-passkey-use-title = Erabili zure passkeya
cloud-acct-passkey-with-code = Kodea postara
cloud-acct-passkey-system = Jarraitu sistemaren leihoan.
cloud-acct-passkey-browser = Jarraitu nabigatzailean.
cloud-acct-passkey-reopen = Berriro ireki
cloud-acct-passkey-in-browser = Probatu nabigatzailean

## Cuenta creada, sesión abierta
cloud-acct-created = Kontua sortuta
cloud-acct-created-sync = Irekitako koadernoa sinkronizatu?
cloud-acct-created-sync-go = Sinkronizatu
cloud-acct-ready = Prest
cloud-acct-ready-sub = Ordenagailu honek zure gakoak ditu.
cloud-acct-see-notebooks = Ikusi nire koadernoak

## Abrir las claves
cloud-acct-open-title = Ireki zure gakoak
cloud-acct-open-sub = Zure enkriptatze-pasahitzarekin.
cloud-acct-open-sub-key = Zure berreskuratze-gakoarekin.
cloud-acct-open-sub-passkey = Zure passkeyak ezin ditu ordenagailu honetan ireki.
cloud-acct-open-sub-exists = Posta honek badu kontua. Sartu zure enkriptatze-pasahitzarekin.
cloud-acct-cant = Ezin duzu sartu?
cloud-acct-rec = Berreskuratze-gakoa
cloud-acct-rec-hint = 4 karaktereko 8 talde.
cloud-acct-device = Saioa duen ordenagailu bat erabili
cloud-acct-device-hint = Honentzako kode bat ematen dizu.
cloud-acct-device-sub = Eskatu kodea zure beste ordenagailuan.
cloud-acct-device-waiting = Kodearen zain…
cloud-acct-device-shown = Zure beste ordenagailuak kodea erakusten du jada.
cloud-acct-device-code = Kodea
cloud-acct-device-again = Beste kode bat eskatu
cloud-acct-newpw-title = Aukeratu pasahitz berri bat
cloud-acct-newpw-sub = Lehengoaren ordez jartzen da.
cloud-acct-save-pw = Pasahitza gorde

## Ayudar a otro equipo
cloud-acct-help-toast = Ordenagailu berri batek sartu nahi du
cloud-acct-help-show = Kodea erakutsi
cloud-acct-help-sub = Idatzi kode hau han. Zuk eskatu ez baduzu, utzi.
cloud-acct-help-code = KODEA
# $time: «4:59».
cloud-acct-help-left = { $time } barru iraungiko da
cloud-acct-help-preparing = Kodea prestatzen…
cloud-acct-help-done = Ordenagailu berriak zure gakoak ditu.
cloud-acct-help-over = Ordenagailu berria ez da sartu

## Diálogos de Ajustes
cloud-acct-confirm-title = Berretsi zure pasahitza
cloud-acct-confirm-sub = Zure kontuaren enkriptatze-pasahitza.
cloud-acct-confirm-go = Berretsi
cloud-acct-change-title = Enkriptatze-pasahitza aldatu
cloud-acct-change-sub = Zure passkeyek eta berreskuratze-gakoak balio dute oraindik.
cloud-acct-change-current = Uneko pasahitza
cloud-acct-change-new = Pasahitz berria
cloud-acct-change-same = Berriak unekoaren desberdina izan behar du.
cloud-acct-changed = Pasahitza aldatuta
cloud-acct-newkey-title = Gako berri bat sortu
cloud-acct-newkey-sub = Uneko gakoak ez du gehiago balioko.
cloud-acct-newkey-go = Sortu
cloud-acct-addpk-title = Passkey bat gehitu

## Errores
cloud-acct-err-offline = Ezin da zerbitzariarekin konektatu.
cloud-acct-err-server = Zerbitzariak huts egin du. Saiatu berriro.
cloud-acct-err-license = Zerbitzari hau geldituta dago: lizentzia falta zaio. Abisatu kudeatzen duenari.
cloud-acct-err-refused = Zerbitzariak ez du onartu.
cloud-acct-err-session = Saioa iraungi da. Sartu berriro.
cloud-acct-err-other = Ezin izan da osatu.
cloud-acct-err-code = Kode okerra.
cloud-acct-err-code-gone = Kode horrek ez du balio jada. Eskatu beste bat.
cloud-acct-err-password = Pasahitz okerra.
cloud-acct-err-password-left = { $count ->
    [one] Pasahitz okerra. Saiakera bat geratzen da.
   *[other] Pasahitz okerra. { $count } saiakera geratzen dira.
}
cloud-acct-err-password-last = Pasahitz okerra. Itxaron minutu batzuk berriro saiatzeko.
cloud-acct-err-space = Ez dago lekurik hodeian.
cloud-acct-err-not-folio = Zerbitzari hori ez da Folio Cloud-ekoa.
cloud-acct-err-recovery = Gako hori ez da zuzena.
# $time: «14:59».
cloud-acct-err-locked = Saiakera gehiegi. Itxaron { $time }.
cloud-acct-err-exists = Posta honek badu kontua.
cloud-acct-err-no-account = Posta honek ez du konturik.
cloud-acct-err-notebook-password = Koaderno honek bere pasahitza du.
cloud-acct-err-confirm = Lehenik berretsi zure pasahitza.
cloud-acct-err-cannot-take = Pertsona horrek ezin du koadernoa hartu: ez du lekurik edo bere kontua ez dago aktibo.
cloud-acct-err-passkey-cancelled = Ez da passkeyrik erabili.
cloud-acct-err-passkey-there = Ordenagailu honek badu jada zure kontuko passkey bat.
cloud-acct-err-passkey-refused = Zerbitzariak ez du passkey hori ezagutzen.
cloud-acct-err-passkey-expired = Denbora agortu da. Saiatu berriro.
cloud-acct-err-passkey-failed = Sistemaren leihoak huts egin du.
cloud-acct-err-passkey-many = Zure kontuak ez du passkey gehiago onartzen.
cloud-acct-err-passkey-off = Zerbitzari honek ez du passkeyrik.
cloud-acct-err-browser = Ezin izan da nabigatzailea ireki.
cloud-acct-err-link-bad = Hori ez da kode bat.
cloud-acct-err-link-wrong = Kode okerra.
cloud-acct-err-link-exhausted = Kode oker gehiegi.
cloud-acct-err-link-expired = Kodea iraungi da.
cloud-acct-err-link-cancelled = Bi ordenagailuetako batean utzi egin da.
cloud-acct-err-link-taken = Beste ordenagailu bat bere kodea erakusten ari da jada.
cloud-acct-err-link-tampered = Norbaitek bi ordenagailuen arteko mezuak aldatu ditu. Gelditu egin da.

## Una cuenta que se está borrando
cloud-acct-going-title = Zure kontua ezabatu egingo da
cloud-acct-going-sub = { $email } eta hodeian dagoena ezabatzeko data: { $date }.
cloud-acct-going-note = Mantentzen baduzu, ez da ezer galtzen. Zure beste ordenagailuetan berriro sartu beharko duzu.
cloud-acct-going-let = Utzi ezabatzen
cloud-acct-going-keep = Kontua mantendu
cloud-acct-going-kept = Zure kontuak hemen jarraitzen du
cloud-acct-err-taken = Posta horrek badu beste kontu bat.
cloud-acct-err-shares = Lehenik beste pertsona bati pasatu behar zaizkio partekatzen dituzun koadernoak.
cloud-acct-err-deleting = Zure kontua ezabatzeko data: { $date }. Sartu pasahitzarekin mantentzeko.

## Hoja de la clave en PDF (la de la cuenta; la de una libreta está en data-security.ftl)
cloud-acct-pdf-file = Folio Cloud
cloud-acct-pdf-heading = FOLIO CLOUD KONTUA
cloud-acct-pdf-created = Sortze-data: { $date }
cloud-acct-pdf-lede-1 = Gako honek zure kontua irekitzen du enkriptatze-pasahitza ahazten baduzu. Foliok ez du kopia
cloud-acct-pdf-lede-2 = irakurgarririk gordetzen, beraz orri hau da dagoen bakarra.
cloud-acct-pdf-step1-1 = Sartu zure postarekin eta,
cloud-acct-pdf-step1-2 = «Ireki zure gakoak» atalean, aukeratu
cloud-acct-pdf-step1-3 = «Ezin duzu sartu?».
cloud-acct-pdf-step3-1 = Foliok kontua irekitzen du eta pasahitz
cloud-acct-pdf-step3-2 = berri bat aukeratzeko eskatzen dizu.
cloud-acct-pdf-warn-1 = Orri hau eta zure posta dituenak zure kontua ireki dezake. Gorde etxeko giltza gordeko
cloud-acct-paste-code = Kodea itsatsi
