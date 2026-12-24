# mermaid-rs-renderer 0.3.1, con un cambio de Folio

Copia de `mermaid-rs-renderer` 0.3.1 (MIT, licencia en esta carpeta) usada con `[patch.crates-io]` desde el
`Cargo.toml` del espacio de trabajo. Se quitaron las pruebas, ejemplos y medidas del paquete original.

Único cambio (marcado con «Folio:»): el reloj es `web_time::Instant` en vez de `std::time::Instant`. En un
navegador el de `std` no existe y pedir la hora cerraba Folio al dibujar un diagrama. En un ordenador es el mismo.

Al subir de versión, volver a aplicar el cambio o quitar el parche si ya no hace falta.
