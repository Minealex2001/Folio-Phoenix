# Registrar Folio en Microsoft (para conectar Outlook y Microsoft 365)

Guía para el dueño. Sirve para que cualquier persona pueda conectar su cuenta de Outlook.com o de Microsoft 365
(también la de una empresa con dominio propio) al calendario de Folio. Se hace **una vez** y vale para Estable,
Beta y Nightly.

Lo único que tienes que pasarme al final es el **«Id. de aplicación (cliente)»**. No es secreto: va en el código
público de Folio, igual que la clave pública de las actualizaciones. **No crees ningún «secreto de cliente» ni
certificado**: Folio no los usa y no deben existir.

Fuentes (leídas el 2026-12-12, páginas actualizadas el 2026-12-05):

- Registro: https://learn.microsoft.com/en-us/entra/identity-platform/quickstart-register-app
- Aplicación de escritorio: https://learn.microsoft.com/en-us/entra/identity-platform/scenario-desktop-app-registration
- Direcciones de vuelta: https://learn.microsoft.com/en-us/entra/identity-platform/reply-url
- Permisos: https://learn.microsoft.com/en-us/entra/identity-platform/quickstart-configure-app-access-web-apis
- Editor verificado: https://learn.microsoft.com/en-us/entra/identity-platform/publisher-verification-overview

Los nombres de menús están en inglés porque así salen en la documentación; si tu portal está en español, el
orden es el mismo.

## Estado

Registrado por el dueño el 2026-12-12. **Application (client) ID: `cbe7786e-52fb-4087-9c46-01c83e3008ca`**
(público; lo usan Estable, Beta y Nightly).

## 0. Antes de empezar: qué cuenta usar

- Microsoft pide una **cuenta de Azure** (se crea gratis) y un «inquilino» (tenant: el directorio de una
  organización). Al crear la cuenta gratuita se crea uno llamado «Default Directory».
- **No uses la cuenta de tu empresa de trabajo**: la aplicación quedaría dentro de su organización y la controlaría
  su departamento de IT.
- **Recomendado:** crea la cuenta con un correo de **Minealex Games** o del dominio de **Folio** (por ejemplo
  `admin@<dominio-de-folio>`), no con tu correo personal. Motivo: más adelante, para el sello de «editor
  verificado», Microsoft exige que la aplicación esté registrada por una cuenta **profesional** (de un inquilino de
  Entra), no por una cuenta Microsoft personal, y que el dominio del editor sea tuyo.
  Si te registras en Azure con una cuenta personal, después crea dentro de tu inquilino un usuario con tu dominio
  (Entra ID › Users › New user) y haz el registro con ese usuario.
- La cuenta necesita como mínimo el rol **Application Developer** (si creaste tú el inquilino, ya eres
  administrador).

## 1. Crear el registro

1. Entra en el centro de administración de Microsoft Entra: https://entra.microsoft.com
2. Si tienes varios inquilinos, cambia al tuyo con el icono de **Settings** (rueda) de la barra superior.
3. Ve a **Entra ID › App registrations** y pulsa **New registration**.
4. **Name:** `Folio` (lo verá la gente en la pantalla de permiso; se puede cambiar después).
5. **Supported account types:** elige **«Any Entra ID Tenant + Personal Microsoft accounts»** (cuentas de cualquier
   organización y cuentas personales). Es la que permite conectar tanto Outlook.com como cuentas de empresa.
6. Deja la dirección de vuelta (Redirect URI) vacía por ahora y pulsa **Register**.
7. En la página **Overview**, copia el **Application (client) ID**. Es lo que me tienes que pasar.
   (El «Directory (tenant) ID» no lo necesito.)

## 2. Decir que es una aplicación de escritorio

8. En el menú de la aplicación: **Manage › Authentication › Add a platform › Mobile and desktop applications**.
9. En «Custom redirect URIs» escribe exactamente: `http://localhost` y guarda.
   - Folio abre tu navegador para iniciar sesión y recibe la respuesta en tu propio equipo; Microsoft ignora el
     puerto en las direcciones `localhost`, así que una sola entrada basta para siempre.
   - No añadas más direcciones `localhost` con puertos distintos.
10. En la misma página, **Advanced settings › Allow public client flows: Yes** y **Save**.

## 3. Permisos

11. **API permissions › Add a permission › Microsoft Graph › Delegated permissions.**
12. Busca y marca:
    - `Calendars.ReadWrite` (leer y escribir tus calendarios: Folio crea y edita eventos, y crea reuniones de Teams)
    - `offline_access` (para no pedir que inicies sesión cada hora)
    - `User.Read` ya viene puesto de serie (para saber el nombre y el correo de la cuenta).
13. Pulsa **Add permissions**. Deben salir en «Configured permissions».
    **No pulses «Grant admin consent»**: eso solo afectaría a tu propio inquilino; cada persona da permiso al
    iniciar sesión.

## 4. Imagen y textos legales (recomendado ya, obligatorio para el sello)

14. En **Branding & properties** (no lo he podido comprobar en la documentación leída: el nombre de la pestaña puede
    variar): logo de Folio, página de inicio (`https://<dominio-de-folio>`), y las direcciones de **condiciones de
    uso** y **política de privacidad** en el dominio de Folio. Son los textos legales que dijiste que pones tú.
15. **Publisher domain:** pon el dominio de Folio o el de Minealex Games (no puede ser `*.onmicrosoft.com`).
    Microsoft pide demostrar que es tuyo (con un registro DNS o un fichero en la web); el portal te lo indica.

## 5. Editor verificado (más adelante, opcional pero útil para empresas)

Sin el sello, en algunas empresas (las que tienen activada la protección de «consentimiento por riesgo») la gente no
podrá dar permiso por su cuenta y verá un aviso de «editor no verificado»: tendrá que aprobarlo su administrador de
IT. Para el sello azul de «verificado»:

- Una cuenta del **Microsoft AI Cloud Partner Program** (Partner Center) verificada, de la empresa (Minealex Games
  encaja), con su identificador «Partner One ID» de la cuenta global (no el de una sede). Es gratis.
- La aplicación registrada con una cuenta **profesional** del inquilino (punto 0) y el inquilino asociado a esa
  cuenta de partner.
- El dominio del correo de la cuenta de partner tiene que coincidir con el dominio del editor (punto 15) o ser un
  dominio verificado del inquilino.
- Lo hace alguien con rol Application Administrator en Entra y Partner Admin en Partner Center, con verificación en
  dos pasos.

Esto no bloquea empezar: Folio funciona sin el sello con cuentas personales y con la mayoría de empresas.

## 6. Qué me pasas y qué hago yo

- Me pasas el **Application (client) ID**. Nada más.
- Yo lo pongo en Folio, conecto el inicio de sesión y lo pruebas con tu cuenta de Outlook de la empresa.
  Si al iniciar sesión aparece «Se necesita la aprobación del administrador», tu empresa exige que IT apruebe las
  aplicaciones: Folio te dará un enlace para pasárselo.

## Lo que no se ha comprobado

- Los nombres exactos de la pestaña de imagen y textos legales (punto 14).
- Si `Calendars.ReadWrite` pide aprobación del administrador en todas las empresas: según la investigación
  (`docs/INVESTIGACION_CALENDARIOS_CUENTAS.md` §2.2) no la pide de serie, pero cada empresa puede restringirlo.
- Si hace falta «Allow public client flows» para este flujo exacto: la documentación lo pone como el paso de las
  aplicaciones de escritorio y no dice que se pueda omitir; se activa por si acaso.
