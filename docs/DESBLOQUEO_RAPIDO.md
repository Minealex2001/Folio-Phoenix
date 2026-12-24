# Desbloqueo rápido de libretas cifradas

Encargo: `docs/encargos/desbloqueo-rapido.md` (PR #12, rama `cloud/desbloqueo-rapido`). Este documento
explica cómo se protege la clave de la libreta en cada sistema, qué puede y qué no puede hacer quien
tenga el disco o la sesión abierta, qué decisiones se tomaron y cómo se prueba. Código:
`crates/app/src/quick_unlock.rs` y `crates/app/src/quick_unlock/{windows,macos,linux,none}.rs`.

## Resumen

- Una libreta cifrada tiene una clave de datos (DEK) que nunca cambia y que va envuelta en «ranuras» del
  fichero `<libreta>.keys`: la de la contraseña, la de la clave de recuperación y ranuras externas
  (`crates/store/src/encrypted.rs`).
- El desbloqueo rápido **no guarda la DEK en el sistema**. Crea una clave aleatoria de 32 bytes que solo
  el sistema entrega tras comprobar que eres tú (Windows Hello, Touch ID o la contraseña del Mac, el
  llavero de la sesión en Linux), y con ella envuelve la DEK en una ranura externa más
  (XChaCha20-Poly1305, como las demás ranuras). Sin esa clave del sistema la ranura no sirve; sin la
  ranura, la clave del sistema no abre nada.
- La ranura se etiqueta `folio-quick/1/<identidad>/<carpeta de la libreta>/<referencia>` y su cifrado
  autentica esos mismos datos (AAD `folio-quick-unlock/v1|<identidad>|<carpeta>|<referencia>`).
  `<identidad>` es la de la compilación (`app.folio`, `app.folio.nightly`, `app.folio.dev`;
  `crates/update/src/channel.rs`): **Nightly y Estable/Beta nunca comparten entradas** ni ranuras.
- La pantalla de bloqueo ofrece el botón («Usar Windows Hello», «Usar Touch ID», «Usar la contraseña del
  Mac», «Abrir con el llavero») además de la contraseña, que **siempre** está.
- El desbloqueo rápido pasa por el limitador de intentos (`keys::attempt`): mientras hay espera el botón
  está desactivado; una llave que no abre la ranura cuenta como intento fallido; cancelar el aviso del
  sistema o que falte la llave no cuenta.

## Qué hacía la app antigua y en qué cambia

La app Flutter (`docs/referencia/seguridad-libreta.md`, S4) guardaba **la DEK en bruto** en
`flutter_secure_storage` (`folio_quick_unlock_dek_b64_<id>`) y pedía una autenticación local antes de
leerla. Diferencias:

| | Flutter | Ahora |
|---|---|---|
| Qué guarda el sistema | La DEK en bruto | Una clave que envuelve una ranura; en Windows, nada secreto |
| Cambiar la contraseña | No lo revocaba | Lo apaga; Ajustes lo vuelve a ofrecer |
| Papelera o borrado | Lo revocaba | Lo revoca (borra la entrada del sistema) |
| Copia de seguridad | — | Las ranuras rápidas no viajan en la copia |
| Lanzarlo solo al abrir | Una vez por instalación | No: el usuario pulsa el botón |
| Linux | Secret Service | Secret Service, con un texto que dice que no hay huella |
| Passkeys | Sí | Fuera de este encargo |

Lanzar el aviso del sistema sin que nadie lo pida se dejó fuera a propósito: un aviso de Hello o Touch
ID que aparece solo al abrir la ventana enseña a aceptar avisos sin pensar.

## Windows: Windows Hello

**Cómo.** `KeyCredentialManager.RequestCreateAsync` crea en el TPM (o en software si no hay TPM) un par
de claves RSA de Hello llamado `<identidad>/desbloqueo-rapido/<referencia>` (`<identidad>/quick-unlock/<referencia>` en una instalación en inglés). Para obtener la clave de
envoltura, Folio pide a Hello que firme un reto fijo (`KeyCredential.RequestSignAsync`): Windows pide
rostro, huella o PIN y firma con la clave privada, que nunca sale del TPM. La clave de envoltura es
`SHA-256("folio-quick-unlock/hello-signature/v1" ‖ firma)`.

Eso funciona porque Hello firma con RSA, SHA-256 y relleno PKCS#1 v1.5 (Microsoft lo indica al explicar
cómo verificar la firma), y la firma RSASSA-PKCS1-v1_5 es determinista: el mismo mensaje con la misma
clave da siempre la misma firma (RFC 8017 §8.2, sin sal ni aleatoriedad, a diferencia de PSS §8.1).
Así **no hay nada secreto guardado fuera del TPM**: ni la DEK ni la clave de envoltura.

Se descartó `UserConsentVerifier` solo, porque solo responde «sí/no» y no libera ningún secreto: la DEK
tendría que estar guardada aparte (DPAPI) y cualquier programa del usuario la leería sin aviso.
DPAPI-NG con descriptor de Hello no tiene una API documentada para aplicaciones de escritorio.

Estados: Hello sin configurar → la opción explica que hay que configurarlo en Configuración; usuario
cancela o prefiere contraseña → cancelado (no cuenta); credencial no encontrada (por ejemplo, tras
restablecer el PIN, que borra las claves de Hello) → «la llave ya no está», se usa la contraseña;
dispositivo bloqueado (TPM en antimartilleo) → no disponible.

**Atacante con el disco** (portátil robado, copia del disco): tiene la ranura, pero la clave de envoltura
sale de una firma que solo produce el TPM de ese equipo tras Hello; el TPM limita los intentos de PIN.
Sin TPM, la clave de Hello va protegida por software con las credenciales de Windows del usuario. No
puede abrir la libreta por esta vía; le queda la contraseña (Argon2id).

**Atacante en la sesión abierta** (un programa con tu usuario): puede pedir a Hello la misma firma, pero
Windows muestra el aviso de Hello y hace falta tu rostro, huella o PIN. Si la libreta ya está abierta,
la DEK está en la memoria de Folio igual que con la contraseña.

Fuentes:
- Microsoft, «Windows Hello» (desarrollo de apps): https://learn.microsoft.com/en-us/windows/apps/develop/security/windows-hello
  (claves en TPM, «SHA256 as the hash algorithm and Pkcs1 for SignaturePadding», `NotFound` tras restablecer el PIN).
- `KeyCredentialManager`: https://learn.microsoft.com/en-us/uwp/api/windows.security.credentials.keycredentialmanager
- `KeyCredential.RequestSignAsync`: https://learn.microsoft.com/en-us/uwp/api/windows.security.credentials.keycredential.requestsignasync
- RFC 8017 (PKCS #1 v2.2), §8.2 RSASSA-PKCS1-v1_5: https://www.rfc-editor.org/rfc/rfc8017#section-8.2

Estado: **solo compila** (CI de Windows). Nadie lo ha visto funcionar. Pasos para el dueño abajo.

## macOS: Touch ID o la contraseña del Mac

**Cómo.** La clave de envoltura es un elemento «contraseña genérica» del llavero de inicio de sesión
(servicio `<identidad> desbloqueo rápido`, o `<identidad> quick unlock` en una instalación en inglés; cuenta = referencia), creado con la API SecItem. Antes de
crearlo y antes de leerlo, Folio pide `LAContext.evaluatePolicy(.deviceOwnerAuthentication)`: Touch ID
(o un Apple Watch emparejado) y, si no hay o falla, la contraseña del Mac.

Lo ideal sería un elemento con control de acceso (`SecAccessControl` con `.userPresence`) en el llavero
de protección de datos, donde es el propio sistema quien exige la huella para entregarlo. Apple explica
que ese llavero usa grupos de acceso que vienen de derechos (entitlements) autorizados por un perfil de
aprovisionamiento, es decir, una app firmada con identificador de equipo (TN3137). Folio todavía no está
firmado (`docs/FIRMA.md`), así que se usa el llavero de fichero. **Cuando Folio se firme**, el elemento
pasará al llavero de protección de datos con control de acceso (pendiente, anotado en el plan).

**Atacante con el disco:** el llavero de inicio de sesión va cifrado con la contraseña del usuario de
macOS; con FileVault, el disco entero. Sin esa contraseña no saca la clave.

**Atacante en la sesión abierta:** el elemento lleva la lista de acceso del llavero de fichero: solo la
app que lo creó lo lee sin preguntar; otro programa hace que macOS muestre «… quiere usar el llavero» y
el usuario tiene que permitirlo. La comprobación de Touch ID la hace Folio, no el llavero: un programa
que se inyecte en Folio podría saltársela. Con la firma y el llavero de protección de datos esa
comprobación la hará el sistema. Sin firma estable, macOS puede volver a preguntar tras actualizar Folio.

Fuentes:
- `LAPolicy.deviceOwnerAuthentication`: https://developer.apple.com/documentation/localauthentication/lapolicy/deviceownerauthentication
- TN3137, «On Mac keychain APIs and implementations»: https://developer.apple.com/documentation/technotes/tn3137-on-mac-keychains
- `SecAccessControlCreateWithFlags`: https://developer.apple.com/documentation/security/secaccesscontrolcreatewithflags(_:_:_:_:)

Estado: la parte del llavero (guardar, comprobar, leer, borrar) se **prueba en CI** de macOS con un
llavero temporal (`real_keychain_round_trip`). Touch ID y el aviso de contraseña: **solo compila**.

## Linux: el llavero de la sesión (Secret Service)

**Cómo.** La clave de envoltura es un secreto del servicio Secret Service de la sesión (GNOME Keyring,
KWallet o KeePassXC) con los atributos `xdg:schema=app.folio.QuickUnlock`, `application=<identidad>` y
`folio-ref=<referencia>`, guardado en la colección por defecto con la crate `oo7` por D-Bus.

**No hay huella.** El llavero se abre con la contraseña de inicio de sesión y, mientras la sesión está
abierta, entrega los secretos sin preguntar. La interfaz lo dice así: «Linux no ofrece huella: la
libreta se abre con el llavero de tu sesión, sin preguntarte mientras la sesión esté abierta. Un
programa que se ejecute con tu usuario podría leer esa llave. La contraseña sigue funcionando.» Si no hay
ningún llavero en marcha, la opción aparece desactivada y explica por qué.

**Atacante con el disco:** el llavero está cifrado en disco con la contraseña de la sesión; sin ella no
saca la clave, y la ranura sola no sirve.

**Atacante en la sesión abierta:** Secret Service no separa aplicaciones: cualquier programa con tu
usuario puede leer la clave y, con el fichero `.keys`, abrir la libreta. Es la diferencia real con
Windows y macOS, y por eso el aviso es un recuadro de advertencia y no un texto de ayuda.

Fuentes:
- Secret Service API (freedesktop.org): https://specifications.freedesktop.org/secret-service-spec/latest/
- `oo7`: https://docs.rs/oo7/0.7/oo7/

Estado: **probado en CI** (Linux, gnome-keyring real en un bus privado): ida y vuelta, y la app bajo
Xvfb abriendo una libreta cifrada con «Abrir con el llavero» (capturas como artefacto). Probado a mano
aquí con todas las rutas de revocación (abajo).

## Ciclo de vida y revocación (decidido)

- **Activar:** Ajustes › Libreta y seguridad › «Desbloqueo rápido». Pide la contraseña (contada por el
  limitador) y después el aviso del sistema. Si algo falla, se borra la entrada recién creada.
- **Apagar:** se quitan la ranura y la entrada del sistema.
- **Cambiar o restablecer la contraseña:** se apaga (ranura y entrada fuera). La DEK no cambia, así que
  técnicamente seguiría abriendo, pero quien cambia la contraseña suele querer cortar el acceso que hubiera.
  Ajustes lo vuelve a ofrecer y el texto de «Cambiar contraseña» lo avisa.
- **Quitar la contraseña** (descifrar la libreta): se borran las entradas del sistema.
- **Papelera o borrado de la libreta:** se borran las entradas del sistema. Si se restaura de la
  papelera, la ranura sin entrada se limpia al siguiente desbloqueo con contraseña.
- **Ranura sin entrada** (alguien borró la entrada a mano, o restableció el PIN de Windows): el botón
  dice que la llave ya no está y pide la contraseña; al desbloquear con contraseña se limpia la ranura.
- **Libreta copiada a otra carpeta:** las ranuras nombran la carpeta original y se ignoran; se limpian sin
  tocar la entrada de la original.
- **Copias de seguridad:** al hacer una copia con la libreta abierta se quitan las ranuras externas de la
  cabecera copiada (`header_for_backup`, con prueba). Una copia sellada sin la DEK conserva los bytes,
  pero las ranuras nombran otra carpeta y la libreta restaurada pide la contraseña.
- **Bloquear ahora, bloqueo automático y al minimizar:** no cambian; el desbloqueo rápido solo es otra
  forma de abrir.

## Pruebas

- `quick_unlock::tests` (13 pruebas, en los tres sistemas): activar con contraseña buena y mala, abrir,
  cancelar, llave que falta, llave corrupta (cuenta en el limitador), limitador en espera, identidades
  separadas, copias a otra carpeta, cambio de contraseña, apagar, limpiar, sistema no disponible. Con un
  almacén falso (`quick_unlock::fake`).
- `folio-store`: `quick_unlock_slots_never_go_into_a_backup`.
- Linux CI: `tools/ci/quick_unlock_keyring.sh` bajo `dbus-run-session` con gnome-keyring.
- macOS CI: `real_keychain_round_trip` con un llavero temporal como predeterminado.

## Pasos para el dueño

Windows (con Hello configurado):
1. Crear una libreta cifrada, Ajustes › Libreta y seguridad › Desbloqueo rápido: escribir la
   contraseña, aceptar con huella, rostro o PIN. Debe decir «Desbloqueo rápido activado».
2. Bloquear (Ctrl+L o «Bloquear ahora»), pulsar «Usar Windows Hello»: debe abrir tras Hello.
3. Repetir y cancelar el aviso de Hello: debe quedarse en la pantalla de bloqueo sin error ni intento contado.
4. Cambiar la contraseña: el interruptor debe quedar apagado; volver a activarlo.
5. Enviar la libreta a la papelera y restaurarla: el botón ya no debe aparecer, o decir que la llave no
   está; con la contraseña se abre.
6. Opcional: en Configuración › Cuentas › Opciones de inicio de sesión, quitar y volver a poner el PIN:
   el botón debe decir que la llave ya no está.

macOS (con y sin Touch ID): los mismos pasos con «Usar Touch ID» o «Usar la contraseña del Mac». Además:
tras actualizar Folio, ver si macOS pregunta por el acceso al llavero (es de esperar mientras no esté firmado).

Linux: los mismos pasos con «Abrir con el llavero» en un escritorio con GNOME Keyring o KWallet.

## Android

El mismo diseño, con la huella y el Keystore: `docs/FOLIO_MOVIL.md`, «Libretas con contraseña».
