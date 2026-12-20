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

[![CI](https://github.com/Minealex2001/Folio-Phoenix/actions/workflows/ci.yml/badge.svg)](https://github.com/Minealex2001/Folio-Phoenix/actions/workflows/ci.yml)

Folio es para Windows, macOS y Linux. Se desarrolla y se prueba a mano en Windows 11; en macOS y Linux
lo compila y lo arranca la integración continua (`.github/workflows/ci.yml`) en cada envío, pero nadie
lo ha usado todavía en esos sistemas.

### Windows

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

### macOS

Hace falta Xcode (o sus herramientas de línea de órdenes: `xcode-select --install`), Rust (`rustup`) y,
para el proceso de transcripción, CMake (`brew install cmake`). `cargo` funciona tal cual.

```sh
cargo run -p folio-app -- --data-dir /tmp/folio-prueba
tools/macos/bundle.sh                 # Folio.app en target/release, con el motor de reuniones (Metal)
PROFILE=debug tools/macos/bundle.sh   # lo mismo en depuración, en target/debug
```

Sin compilar: cada ejecución de la CI deja el artefacto `Folio-macos-debug` (un `Folio.app` de
depuración, sin firmar ni notarizar y sin el motor de reuniones). Tras descomprimirlo, macOS lo bloquea
por venir de internet: `xattr -dr com.apple.quarantine Folio.app` antes de abrirlo.

Para grabar reuniones, Folio tiene que ir como `Folio.app` (el sistema pide permiso de micrófono y de
«grabación de audio del sistema» con los textos de `tools/macos/Info.plist`; el audio del sistema
necesita macOS 14.6 o posterior). Los datos van en `~/Library/Application Support/FolioDev` (depuración)
o `Folio2`.

### Linux

Además de Rust hacen falta, en Debian/Ubuntu:

```sh
sudo apt install pkg-config clang libclang-dev libasound2-dev libpipewire-0.3-dev libfontconfig-dev \
  libfreetype-dev libwayland-dev libxkbcommon-dev libxkbcommon-x11-dev libx11-xcb-dev libxcb1-dev \
  libvulkan-dev libdbus-1-dev
cargo run -p folio-app -- --data-dir /tmp/folio-prueba
cargo build --release --manifest-path crates/meeting-worker/Cargo.toml --target-dir target/worker   # motor de reuniones (Vulkan; necesita además cmake y glslc)
tools/linux/install.sh target/release/folio   # en ~/.local: lanzador, tipo de fichero .foliobackup
```

El audio del sistema se graba a través de PipeWire. Los datos van en `$XDG_DATA_HOME/FolioDev`
(por defecto `~/.local/share/FolioDev`) o `Folio2`.

## Documentación

- [`docs/PLAN_MIGRACION.md`](docs/PLAN_MIGRACION.md): plan de la reescritura y decisiones.
- [`crates/ui/DESIGN.md`](crates/ui/DESIGN.md): reglas del sistema de diseño.
- [`docs/INVESTIGACION_QUILL.md`](docs/INVESTIGACION_QUILL.md),
  [`docs/INVESTIGACION_IA_LOCAL.md`](docs/INVESTIGACION_IA_LOCAL.md) y
  [`docs/INVESTIGACION_DIARIZACION.md`](docs/INVESTIGACION_DIARIZACION.md): estudios previos del
  asistente, los modelos locales y la detección de hablantes.
- [`CLAUDE.md`](CLAUDE.md): reglas de trabajo del proyecto, cómo probar en la app y trampas conocidas de
  GPUI.

## Apoya Folio

Folio es gratuito y local: tus notas se quedan en tu dispositivo. Si quieres apoyar su
desarrollo, puedes hacerlo en [GitHub Sponsors](https://github.com/sponsors/Minealex2001),
con una aportación mensual o puntual. Patrocinar no desbloquea funciones: ayuda a cubrir la
firma de binarios, el dominio y, más adelante, los servidores de Folio Cloud.

### Patrocinadores

Todavía no hay patrocinadores. ¿Te animas a ser el primero?
[Apoya Folio en GitHub Sponsors](https://github.com/sponsors/Minealex2001).

<!-- Los patrocinadores de los niveles con nombre o logo en el README se añaden aquí. -->

## Licencia

Código propietario. Todos los derechos reservados.

## Licencias de terceros

Folio incluye componentes de código abierto, tipografías e iconos, y descarga modelos al usarlos; cada uno
conserva su licencia. Los textos completos están en [`THIRD-PARTY-NOTICES.md`](THIRD-PARTY-NOTICES.md) y
dentro de la app (Ajustes › Acerca de › Licencias de terceros); el inventario por binario y sistema, en
[`licenses/INVENTARIO.md`](licenses/INVENTARIO.md), y la revisión, en [`docs/LICENCIAS.md`](docs/LICENCIAS.md).
Se regeneran con `./x.ps1 licenses` (`--check` falla si están desfasados o aparece una licencia no admitida
en [`about.toml`](about.toml)).
