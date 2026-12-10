# Plataforma, distribución, actualizaciones y diagnóstico

Fuente: FEATURES.md §1 (l. 94-125), §34 (1697-1718), §35 (1719-1735), §36 (1736-1760), §38 (1778-1804), §51 (2334-2350), §54-§55 (2383-2402), apéndice de compilación (2459-2529); `docs\platform\WINDOWS_DESKTOP.md`. Código: `lib\desktop\`, `lib\services\update\`, `lib\services\telemetry\`, `lib\services\app_logger.dart`.

## D1. Plataformas y ventana de escritorio

- **Qué hace**: soporte Windows, macOS, Linux, Android, iOS y web (la web mantiene libreta v0 en IndexedDB, sin bandeja, hotkeys, protocolo, instancia única, pantalla completa ni actualizador).
- **Opciones y valores por defecto**: barra de título nativa del SO; ventana mínima 1280x720; **no se recuerda posición ni tamaño**. Instancia única (mutex Win32): un segundo arranque restaura **y maximiza** la ventana existente y le pasa un argumento `folio://`. Protocolo `folio://` registrado en el registro de usuario en cada arranque (Windows). `--meeting-worker` lanza el proceso auxiliar de reuniones. Bandeja: menú «Abrir», «Buscar», «Bloquear», «Cerrar aplicación»; clic izquierdo muestra la ventana; `closeToTray` defecto true, `minimizeToTray` defecto false (oculta al pasar a inactivo/pausado/oculto). «Iniciar con Windows» (false; solo Windows). Notificaciones de Windows (false). Los Jump Lists de la barra de tareas **no están integrados** (WINDOWS_DESKTOP.md).
- **Dónde aparece**: Ajustes > Escritorio; bandeja del sistema.
- **Reglas y casos límite**: Windows: instalador y bandeja con `tray_manager`; WebAuthn en Windows no se lanza solo.
- **Dependencias**: `window_manager`, `tray_manager`, `hotkey_manager`.
- **Fuente**: §1; código.
- **En la reescritura**: «Bandeja, instancia única, protocolo, autoarranque» F3; «Jump Lists» listadas como novedad nativa.

## D2. Banner beta, actualizaciones y novedades

- **Qué hace**: avisos de versión.
- **Opciones y valores por defecto**: banner «Estás usando una versión beta…» con «Entendido» (`betaBannerDismissed` false, descarte persistente). Actualizador (solo distribuciones con autoactualización desde GitHub; no Store): `checkUpdatesOnStartup` **true**, canal `updateReleaseChannel` estable (Release) o Beta, campos de repositorio propietario/nombre, «Buscar actualizaciones»; diálogo «Actualización disponible» / «Beta disponible» con «Más tarde» / «Actualizar ahora». Notas de versión (`lastSeenReleaseNotesVersion`) se abren solas tras actualizar.
- **Dónde aparece**: diálogo al arranque; Ajustes > Acerca de.
- **Reglas y casos límite**: no hay banner de «sin conexión».
- **Dependencias**: GitHub Releases.
- **Fuente**: §35.
- **En la reescritura**: «Actualizaciones y notas de versión» F3.

## D3. Telemetría, informes y logs

- **Qué hace**: estadísticas anónimas, informes de fallos y registro local.
- **Opciones y valores por defecto**: `telemetryEnabled` **true** (también en onboarding), `autoCrashReports` true; «Reportar un error» (envía a YouTrack vía backend), «Descargar mis datos», «Salud de Folio», «Privacidad y permisos». Registro: `AppLogger` con fichero local, copiable desde Ajustes (rotación: no documentado). Sin envío de contenido de libretas.
- **Dónde aparece**: Ajustes > Acerca de > «Tu privacidad».
- **Reglas y casos límite**: sin telemetría de contenido.
- **Dependencias**: backend.
- **Fuente**: §36, §38.
- **En la reescritura**: «Telemetría opt-in/opt-out y logs» F3 (decisión: el plan la quiere en F3; la app activa por defecto).

## D4. Licencias y distribución

- Pantalla de licencias de terceros (`showLicensePage`) y «Acerca de» con versión (§51). Distribución: instalador de Windows (plantilla `installer\folio_setup.iss.template` + `tool\windows\build_installer.ps1`, versión nueva; el HEAD cita `installer.iss`), MSIX (Microsoft Store), macOS, Linux, Android, web/PWA. Compilación y apéndices (l. 2459-2529): consultar la fuente.
- **En la reescritura**: «Instalador y distribución» F7+ (fuera de alcance principal).

## D5. §54 y §55 (tienda de apps y panel de telemetría)

FEATURES.md los describe, pero **no existen en el código** (`features\app_store`, `features\telemetry_dashboard`). No se documentan como funciones; ver `diferencias-con-el-plan.md` (preguntas al autor). `docs\platform\APP_STORE_GUIDE.md` no se leyó.
