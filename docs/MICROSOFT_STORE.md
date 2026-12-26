# Folio en Microsoft Store (2026-12-26)

El dueño: «es donde más gente la tengo que la usa». El Folio de Flutter ya tiene ficha en la Store, con su identidad de paquete. El
nuevo puede ir en la misma ficha: a quien ya lo tenga le llega como una actualización. Así se hace el paquete y qué cambia dentro.

## Hacer el paquete

- **En GitHub:** Actions › Release › Run workflow, con «Sistemas» `store` (en Beta y Estable, `todo` ya lo incluye). El artefacto
  `microsoft-store` trae `Folio-<versión>-store.msixupload` (el que se sube) y el `.msix`. Folio no lo publica solo en la Store.
- **En un Windows con el SDK:** `pwsh tools\windows\msix.ps1 -Stage <carpeta> -Version 0.1.0`, con `folio.exe` y lo que lleva al lado.

La identidad (`-Name`, `-Publisher`, `-PublisherName`) es la de Partner Center › Identidad del producto, la misma que usaba el Folio
anterior. No es un secreto: va en cada paquete instalado. El manifiesto está en `deploy/msix/AppxManifest.xml`.

**Versión:** cuatro números que siempre crecen; el primero no puede ser 0 y el último es de la Store. 0.1.2-beta.3 es `1.1.2003.0` y la
0.1.2 definitiva, `1.1.2999.0`: siempre por encima de las del Folio anterior (0.x).

**Sin certificado:** el paquete se sube sin firmar y lo firma Microsoft. No hace falta comprar ninguno para la Store.

## Qué cambia dentro de la Store

Folio lo sabe al arrancar (`folio_update::store::packaged`):

| | Instalador | Store |
|---|---|---|
| Actualizar | Folio | Microsoft Store (Ajustes lo dice y la abre) |
| Datos | `%LOCALAPPDATA%\Folio2` | `FolioStore`, dentro de la carpeta del paquete |
| Abrir al iniciar | Registro | Tarea de inicio del manifiesto |
| `.foliobackup` y `folio://` | Registro | Manifiesto |

**Desinstalar el de la Store borra sus libretas** del equipo, como ya pasaba con el Folio anterior: Windows guarda lo de cada paquete en
una carpeta suya. Quedan las copias de seguridad, que van a Documentos, y lo que esté en Folio Cloud. Windows permite evitarlo solo con un
permiso (`unvirtualizedResources`) que Microsoft reserva para otros casos.

Los datos no se comparten con el Folio del instalador a propósito: Windows cambiaría en su sitio la libreta del otro y dejaría aparte el
fichero `-wal` de SQLite, y la libreta podría estropearse. Para pasar de uno a otro, una copia de seguridad o Folio Cloud.

## Lo que tiene que hacer el dueño

1. **Probarlo antes con pocos.** En Partner Center, un «paquete piloto» (package flight) lo da solo a las personas que elijas. Quien
   tiene el Folio anterior tiene ahí sus libretas: comprobar que el primer uso las encuentra y las importa, también una con contraseña.
2. **Opciones del envío:** explicar para qué se usa `runFullTrust` (es una aplicación de escritorio que abre ficheros del usuario).
3. **Privacidad:** la ficha pide la dirección de una política de privacidad, porque Folio puede usar el micrófono, cuentas y la nube.
4. **IA:** la ficha pregunta si la aplicación genera contenido con IA (sí: Quill), y las normas piden una forma de avisar de contenido
   inadecuado.
5. **Pagos:** a una aplicación que no es un juego se le permite su propio sistema de pago.

## Qué está probado

La Release instala el paquete en un Windows de GitHub con un certificado de prueba (`tools/ci/store-package.ps1`): se instala, arranca,
guarda sus datos en su carpeta, se enciende «Abrir al iniciar» y se desinstala. **Sin probar:** subirlo a Partner Center, la
certificación, y actualizar sobre el Folio de Flutter instalado desde la Store.

Fuentes (learn.microsoft.com): `windows/msix/desktop/desktop-to-uwp-manual-conversion`, `windows/msix/desktop/flexible-virtualization`,
`windows/msix/desktop/desktop-to-uwp-behind-the-scenes`, `windows/apps/publish/publish-your-app/msix/app-package-requirements`,
`windows/apps/publish/store-policies`.
