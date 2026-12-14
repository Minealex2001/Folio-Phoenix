# Icono de Folio (provisional)

`folio.svg` es **provisional**: la hoja de la interfaz (Lucide, ISC) en verde musgo sobre un cuadrado
oscuro, hasta que Folio tenga su icono de verdad. Es la única fuente: no hay `.ico`, `.icns` ni PNG en el
repositorio. Para cambiar el icono basta con sustituir este fichero (1024×1024, con márgenes: macOS no
recorta).

Se convierte al compilar con `tools/folio-icons` (Rust puro, `resvg`):

- `folio.exe` lleva `folio.ico` como recurso 1 (`crates/app/build.rs`): lo usan el Explorador, la barra
  de tareas, la ventana (GPUI carga el icono 1) y los ficheros `.foliobackup`.
- El instalador de Windows (`SetupIconFile`), `Folio.app` (`Contents/Resources/folio.icns` y, para
  macOS 26 y posteriores, `Assets.car`: `tools/macos/icons.sh`) y el AppImage
  (`folio.png` y `usr/share/icons/hicolor/<tamaño>/apps/folio.png`) los generan los guiones de
  `tools/` con `cargo run -p folio-icons -- <carpeta>`.

El icono de la bandeja y de la barra de menús (`crates/app/src/tray.rs`) también sale de aquí
(`folio_icons::rgba`), con un punto rojo mientras se graba.

Para macOS 26+ `folio-icons` escribe un documento de Icon Composer (`AppIcon.icon`): el color de relleno
es el `fill` del primer `<rect>` y la capa es el grupo `<g id="glyph">`. Si se cambia el SVG, conservar
los dos.
