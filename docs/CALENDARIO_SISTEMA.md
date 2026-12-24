# Calendario del sistema

Pedido por el dueño el 2026-12-14: su empresa no deja conectar su cuenta de Outlook a Folio (acceso
condicional), pero sí al Calendario del Mac. Folio lee el calendario que ya tiene el sistema, con todas
las cuentas que haya en él, en los tres sistemas («quiero que en todos se permita leer el calendario del
sistema», aunque en Windows no lo alimente Outlook).

**Solo lectura.** Folio nunca crea, cambia ni borra nada en los calendarios del sistema. Se lee en
local y se guarda en la libreta (cifrada si la libreta lo está), como las demás cuentas. Por defecto **nada sale del equipo**, tampoco
con Folio Cloud. El usuario puede cambiarlo (dueño, 2026-12-24): «Ver también en mis otros equipos», en «Configurar» del calendario;
entonces sus eventos se ven, cifrados y en solo lectura, en los demás equipos y en la web. Al apagarlo desaparecen de ellos.

En la libreta de los demás equipos la cuenta tiene el proveedor `system-far` (`Store::cal_account_share`, `crdt/own/things.rs`):
se enseña y no se lee nunca allí, donde el calendario del sistema es otro.

## Cómo está hecho

- `crates/app/src/syscal.rs`: la interfaz `Backend` (permiso, pedir permiso, calendarios, eventos de un
  rango, abrir los ajustes de privacidad), `SystemProvider` (un `CalendarProvider` «cuenta» con id
  `system`, sin secreto) y un motor simulado para pruebas (`FOLIO_FAKE_SYSCAL=<json>`, solo debug).
- Un motor por sistema en `syscal/{macos,windows,linux}.rs` (`none.rs` en los demás).
- La app lo trata como una cuenta más (`cal_accounts.rs`): una por libreta, una fuente por calendario
  elegido, se sincroniza entera cada 5 minutos, ventana de 180 días atrás y 400 adelante. Sin permiso no
  pide «Volver a iniciar sesión»: lo explica y ofrece abrir los ajustes de privacidad y volver a comprobar.
- Pantalla: tarjeta en Ajustes › Integraciones y en «Conectar calendarios» del calendario; diálogo sin
  formulario (qué se lee → permiso del sistema → elegir calendarios). Los eventos salen como «solo
  lectura»: no se editan, no se arrastran y sus calendarios no aparecen como destino de eventos nuevos.

## Por sistema

### macOS — EventKit

- Lee el almacén de Calendario del Mac, con todas sus cuentas (Exchange, iCloud, Google…). Las
  repeticiones las expande EventKit: un evento por cada vez.
- Permiso: el aviso del sistema la primera vez; luego Ajustes del Sistema › Privacidad y seguridad ›
  Calendarios. **macOS no tiene permiso de solo lectura**: para leer hay que pedir «acceso completo»
  (Apple, «Accessing the event store»). El diálogo de Folio lo avisa; Folio solo lee.
- `Info.plist` lleva `NSCalendarsFullAccessUsageDescription` (macOS 14+) y `NSCalendarsUsageDescription`
  (anteriores); `entitlements.plist`, `com.apple.security.personal-information.calendars` (obligatorio con
  Hardened Runtime). El permiso solo se puede pedir abriendo `Folio.app`, no el binario suelto (sin
  Info.plist Folio lo dice en vez de pedirlo).
- Mientras Folio no esté firmado con un certificado de Apple, es probable que macOS vuelva a pedir el
  permiso con cada versión nueva (la firma provisional cambia con cada compilación; foros de Apple, sin
  probar).
- Estado: **solo compila**; en CI se comprueba que EventKit responde sin pedir nada (el ejecutor no tiene
  permiso de calendario). Falta que el dueño lo pruebe en su Mac.

### Windows — almacén de citas

- `Windows.ApplicationModel.Appointments` (`RequestStoreAsync(AllCalendarsReadOnly)`): los calendarios de
  las cuentas añadidas a Windows y de las apps que escriben en ese almacén. El Outlook nuevo no escribe en
  él (y la app Correo y Calendario se retiró el 31-12-2024), así que la cuenta de trabajo del dueño no
  aparecerá ahí.
- Microsoft documenta que esa API pide la capacidad `appointmentsSystem`, que se declara en un paquete.
  Folio se instala sin paquete (Inno Setup). Si Windows lo rechaza por eso, Folio dice que esta instalación
  no puede leerlo («Windows solo deja leer su calendario a las aplicaciones instaladas como paquete…»).
  El arreglo sería registrar desde el instalador un paquete de identidad («package with external
  location»), que necesita el certificado de firma (`docs/FIRMA.md`).
- Las reuniones canceladas no se muestran. Permiso: Configuración › Privacidad › Calendario.
- Estado: **solo compila**; la sonda de CI (`real_system_calendar_probe`) dice qué responde Windows a un
  ejecutable sin paquete. Resultado en `windows-latest` (2026-12-14): sin identidad de paquete,
  `RequestStoreAsync` devuelve `0x80070424` («el servicio especificado no existe»), no «acceso denegado»:
  el ejecutor (Windows Server sin sesión) no tiene el servicio de datos de calendario, así que no aclara qué
  pasa en un Windows de escritorio. Folio lo muestra como no disponible, sin colgarse.

### Linux — Evolution Data Server

- Lee por D-Bus las fuentes de calendario de Evolution Data Server: lo que muestran GNOME Calendar y
  Evolution, también las cuentas de GNOME Online Accounts. Las series llegan con su regla de repetición.
- Sin permiso que pedir (un AppImage no va aislado). Si no hay Evolution Data Server, Folio lo dice.
- KDE (Akonadi): **sin hacer**.
- Estado: **probado en CI** (`tools/ci/eds_round_trip.sh`: EDS 3.52 de Ubuntu en un bus privado, un
  calendario local con eventos inventados: con hora, de día entero, semanal con zona horaria, excepción y
  una vez movida) y la pantalla probada con el motor simulado bajo Xvfb.

## Pendiente

- macOS: probar en el Mac del dueño con la cuenta de trabajo (permiso, eventos de varios días y de día
  entero, colores, avisos).
- Windows: resultado de la sonda de CI y prueba en el PC del dueño; si hace falta identidad de paquete,
  esperar al certificado.
- Linux: cuentas reales de GNOME Online Accounts (Microsoft 365, Google, Nextcloud); KDE.
- Sin ver: el paso «Esperando el permiso del sistema…» con un aviso real, «Reducir movimiento» y tema
  claro en lo nuevo.
