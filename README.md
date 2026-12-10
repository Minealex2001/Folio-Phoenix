# Folio Phoenix

Folio es una aplicación de notas y trabajo personal al estilo de Notion: páginas hechas de bloques,
tareas y tableros, calendario, reuniones con transcripción local y, más adelante, un asistente (Quill)
que conoce la libreta.

Este repositorio es la reescritura de Folio en **Rust + GPUI**. La aplicación original está hecha en
Flutter y vive en otro repositorio; aquí se rehace entera para escritorio, empezando por Windows 11.

> En desarrollo. Todavía no hay instalador ni versiones publicadas, y el formato de los datos puede
> cambiar.

## Qué funciona hoy

- **Editor de páginas** por bloques, con enlaces y menciones plegados, y captura rápida.
- **Tareas y Kanban**: las tarjetas son los bloques de tarea de la página.
- **Calendario**, con fuentes externas ICS detrás de una interfaz de proveedor.
- **Reuniones**: grabación de micrófono y audio del sistema, transcripción local con Whisper,
  marcadores, reproducción y ventana flotante.
- **Vista de grafo** de la libreta.
- **Libretas cifradas** opcionales.
- **Folio en segundo plano**: icono en la bandeja, cerrar a la bandeja, instancia única y arranque con
  Windows.

Lo pendiente y lo que está sin verificar se lleva en [`CLAUDE.md`](CLAUDE.md) («Estado y pendientes») y
en [`docs/PLAN_MIGRACION.md`](docs/PLAN_MIGRACION.md).

## Estructura

| Crate | Qué es |
|---|---|
| `crates/app` (`folio-app`) | La aplicación: ventana, pantallas, editor, ajustes. Binario `folio`. |
| `crates/ui` (`folio-ui`) | Sistema de diseño: tokens, componentes, iconos y mockups aprobados. |
| `crates/core` (`folio-core`) | Modelo de dominio y lógica sin interfaz (calendario, proveedores). |
| `crates/store` (`folio-store`) | Almacén de la libreta en SQLite, migraciones y cifrado. |
| `crates/meeting` (`folio-meeting`) | Captura de audio, sesión de grabación, reproductor y descarga de modelos. |
| `crates/meeting-worker` | Proceso aparte que transcribe con Whisper (Vulkan); habla NDJSON por stdio. |
| `crates/audio` | Prototipo antiguo de captura y transcripción en el mismo proceso. No forma parte de la app. |
| `crates/llm-worker` | Prototipo del motor de modelos locales para Quill. No forma parte de la app. |

## Compilar y ejecutar

Hace falta Windows 11, Rust (edición 2024) y las herramientas de compilación de MSVC. El proceso de
transcripción necesita además CMake, libclang y, para usar la gráfica, el SDK de Vulkan.

Todo pasa por `x.ps1`, desde PowerShell en la raíz del repositorio; `cargo` a secas no encuentra el
enlazador de MSVC.

```powershell
./x.ps1 run -p folio-app
```

```powershell
./x.ps1 worker
```

```powershell
./x.ps1 test --workspace
```

`./x.ps1 worker` compila el proceso de transcripción y lo copia junto a `folio.exe`; sin él, Reuniones
no puede grabar ni transcribir.

Para probar sin tocar los datos de uso diario, usa una carpeta aparte:

```powershell
./x.ps1 run -p folio-app -- --data-dir C:\Temp\folio-prueba
```

Los datos de la versión de desarrollo se guardan en `%LOCALAPPDATA%\FolioDev`.

## Documentación

- [`docs/PLAN_MIGRACION.md`](docs/PLAN_MIGRACION.md): plan de la reescritura y decisiones.
- [`crates/ui/DESIGN.md`](crates/ui/DESIGN.md): reglas del sistema de diseño.
- [`docs/INVESTIGACION_QUILL.md`](docs/INVESTIGACION_QUILL.md),
  [`docs/INVESTIGACION_IA_LOCAL.md`](docs/INVESTIGACION_IA_LOCAL.md) y
  [`docs/INVESTIGACION_DIARIZACION.md`](docs/INVESTIGACION_DIARIZACION.md): estudios previos del
  asistente, los modelos locales y la detección de hablantes.
- [`CLAUDE.md`](CLAUDE.md): reglas de trabajo del proyecto, cómo probar en la app y trampas conocidas de
  GPUI.

## Licencia

Código propietario. Todos los derechos reservados.

## Licencias de terceros

Folio incluye componentes de código abierto, tipografías e iconos, y descarga modelos al usarlos; cada uno
conserva su licencia. Los textos completos están en [`THIRD-PARTY-NOTICES.txt`](THIRD-PARTY-NOTICES.txt) y
dentro de la app (Ajustes › Acerca de › Licencias de terceros); el inventario por binario y sistema, en
[`licenses/INVENTARIO.md`](licenses/INVENTARIO.md), y la revisión, en [`docs/LICENCIAS.md`](docs/LICENCIAS.md).
Se regeneran con `./x.ps1 licenses` (`--check` falla si están desfasados o aparece una licencia no admitida
en [`about.toml`](about.toml)).
