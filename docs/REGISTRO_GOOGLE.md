# Registrar Folio en Google (para conectar Google Calendar)

Guía para el dueño. Se hace una vez y vale para Estable, Beta y Nightly. Hasta entonces, Google sale en Folio como «Próximamente»: el
código está hecho (`crates/core/src/calendar/google/`, `crates/app/src/cal_oauth.rs`) y probado contra un servidor de mentira, **no con una cuenta real**.

Fuentes (leídas el 2026-12-26): https://developers.google.com/identity/protocols/oauth2/native-app y
https://developers.google.com/workspace/calendar/api/auth. Lo que exige la verificación, en `INVESTIGACION_CALENDARIOS_CUENTAS.md`, § 1.3.

## Pasos

1. Entra en https://console.cloud.google.com con la cuenta de Folio o de Minealex Games y crea un proyecto llamado `Folio`.
2. **APIs y servicios › Biblioteca:** activa **Google Calendar API**.
3. **Google Auth Platform › Marca:** nombre `Folio`, logo, página de inicio y política de privacidad, las dos en tu dominio.
4. **Público:** «Externo».
5. **Acceso a datos:** añade estos dos permisos y ninguno más:
   - `https://www.googleapis.com/auth/calendar.events` (ver y editar eventos)
   - `https://www.googleapis.com/auth/calendar.calendarlist.readonly` (ver la lista de calendarios)
6. **Clientes › Crear cliente:** tipo **App de escritorio**. Google da un «ID de cliente» y un «secreto de cliente».
7. En GitHub, en el repositorio, **Settings › Secrets and variables › Actions**:
   - pestaña *Variables*: `FOLIO_GOOGLE_CLIENT_ID` con el ID;
   - pestaña *Secrets*: `FOLIO_GOOGLE_CLIENT_SECRET` con el secreto.

La siguiente versión que se publique ya deja conectar Google. En una app de escritorio ese secreto no protege nada (va dentro del programa, y
Google lo dice así), pero no se escribe en el repositorio.

Para compilarlo en tu PC, las mismas dos variables de entorno antes de `./x.ps1`.

## Mientras Google no verifique Folio

- En modo **prueba**, solo entran las cuentas que apuntes (hasta 100) y hay que volver a iniciar sesión cada 7 días.
- Publicada sin verificar, sale el aviso «Google no ha verificado esta aplicación» y hay un tope de 100 personas en total.
- Para quitarlo, **Centro de verificación**: dominio comprobado en Search Console, política de privacidad que cuente qué se hace con los calendarios y
  un vídeo en inglés del inicio de sesión. Google calcula unos 10 días hábiles.

## Qué comprobar con una cuenta real

- Que el inicio de sesión vuelve a Folio y que se piden los dos permisos.
- Crear, cambiar y borrar un evento; una serie; cambiar una sola vez de una serie; un evento de todo el día.
- Que un cambio hecho en Google llega, también al borrar una serie entera.
- «Crear reunión de Meet en los eventos nuevos».

## Pruebas sin cuenta (solo compilaciones de depuración)

`FOLIO_GOOGLE_TEST_AUTHORITY=http://127.0.0.1:<puerto>` (con `/auth` y `/token`) y `FOLIO_GOOGLE_TEST_API=http://127.0.0.1:<puerto>`.
