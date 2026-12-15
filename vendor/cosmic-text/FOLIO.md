# cosmic-text 0.19.0, con un cambio de Folio

Copia de `cosmic-text` 0.19.0 (MIT o Apache-2.0, licencias en esta carpeta) usada con `[patch.crates-io]`
desde el `Cargo.toml` del espacio de trabajo. Se quitaron las pruebas, ejemplos, fuentes y capturas del
paquete original.

Único cambio (`src/font/fallback/mod.rs`, marcado con «Folio:»): cuando una palabra tiene un emoji, las
fuentes de emoji en color se prueban antes que las de reserva sans-serif. Sin él, en Linux «DejaVu Sans»
dibujaba parte de los emojis (las caritas) en blanco y negro mientras otros salían en color. Solo afecta a
Linux: en Windows y macOS el texto lo pinta el sistema (DirectWrite / Core Text).

Al subir de versión GPUI, comprobar si su `cosmic-text` cambia y volver a aplicar el cambio o quitar el parche.
