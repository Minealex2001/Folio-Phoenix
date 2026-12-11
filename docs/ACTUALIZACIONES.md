# Actualizaciones de Folio

Cómo se actualiza Folio solo, qué está firmado con qué y lo que tiene que hacer el dueño a mano.
Decisiones de partida: CLAUDE.md, sección «Distribución». Código: `crates/update` (`folio-update`, sin
interfaz), `crates/app/src/updates.rs` y `update_ui.rs` (Ajustes › Actualizaciones), `tools/folio-sign`
(la herramienta de firma) y `.github/workflows/release.yml` (publicar y firmar).

## Cómo funciona

1. **Índice firmado por canal.** Cada publicación deja en la versión de GitHub con la etiqueta
   `update-index` un fichero pequeño por canal: `folio-update-stable.json`, `folio-update-beta.json`,
   `folio-update-nightly.json`. Dice versión, fecha, notas, formato de libreta y, por sistema
   (`windows-x86_64`, `macos-aarch64`, `linux-x86_64`), la URL, el tamaño y el SHA-256 del archivo.
   Va firmado con **Ed25519** con una clave propia de Folio, independiente de los certificados de
   Windows y Apple. La app lleva dentro la clave pública y comprueba la firma (`verify_strict`) antes
   de leer nada del índice. Un índice más antiguo que uno ya visto se rechaza (nadie puede servir una
   lista vieja para que no veas una versión nueva).
2. **Reglas de canal.** Solo se ofrece una versión más nueva que la instalada. Beta recibe también las
   Estables (una Estable es una Beta que aguantó); Estable solo Estable; Nightly solo Nightly. Si bajas
   de Beta a Estable, Folio **no instala una versión más antigua**: espera a que Estable alcance la tuya.
3. **Nightly va aparte.** Es otra app, «Folio Nightly», con otro identificador, otra carpeta de datos
   (`FolioNightly`), otra clave de instancia única, otra entrada de arranque y otra asociación de
   `.foliobackup`. Elegir Nightly desde Folio instala Folio Nightly a su lado y no toca tus libretas.
   La identidad se decide al compilar (`FOLIO_CHANNEL=nightly`).
4. **Descarga.** Solo HTTPS, redirecciones seguidas a mano y solo hacia `github.com`,
   `objects.githubusercontent.com` y `release-assets.githubusercontent.com`. Si se corta, se reanuda
   donde se quedó. El archivo cuenta solo si su tamaño y su SHA-256 coinciden con el índice firmado; si
   no, se borra. El estado (descargando, lista, aplicándose) se guarda en `<datos>/updates/state.json` y
   sobrevive a un reinicio.
5. **Antes de un formato de libreta nuevo**, Folio hace una copia de seguridad de **todas** las libretas
   con el motor de copias de siempre, en `<carpeta de copias>/Antes de actualizar a <versión>`. Las
   cifradas siguen cifradas (las que no están abiertas se copian «selladas», byte a byte). Si una sola
   falla, no se instala nada.
6. **Aplicar** («Reiniciar para actualizar»). Nunca durante una reunión, una copia de seguridad o una
   importación/exportación. Justo antes, el archivo se vuelve a comprobar.
   - Windows: se ejecuta el instalador de Inno Setup en silencio, para el usuario
     (`/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /CLOSEAPPLICATIONS /FOLIORELAUNCH=1`), con el archivo
     abierto sin permiso de escritura para nadie desde la comprobación hasta que arranca. El instalador
     vuelve a abrir Folio al terminar.
   - macOS: se descomprime el nuevo `Folio.app` junto al actual, se comprueba su identificador y se
     cambian las dos carpetas de un golpe (`renamex_np` con `RENAME_SWAP`). Folio se reabre solo.
   - Linux: el nuevo AppImage se copia junto al actual (comprobando el hash al copiar) y se renombra
     encima. Folio se reabre solo.
   - Una copia que no vino del instalador (una compilación suelta, `cargo run`) lo dice y no se toca.

## Lo que tiene que hacer el dueño

Hasta que no se hagan estos tres pasos, la app dice «Esta compilación no lleva la clave pública de las
versiones: no puede actualizarse sola» y no comprueba nada. Es a propósito.

1. **Crear la clave**, en tu PC y **fuera del repositorio**:

   ```
   cargo run -p folio-sign -- keygen --secret-out C:\ruta\fuera\del\repo\folio-update.key
   ```

   Imprime la clave pública (base64) y su identificador. El fichero `.key` es la clave privada: guárdalo
   en un gestor de contraseñas o en un sitio seguro, con copia. Si se pierde, las copias ya instaladas no
   podrán actualizarse a versiones firmadas con otra clave (habría que reinstalar a mano). Si alguien la
   consigue, podría firmar actualizaciones: no la subas nunca a ningún sitio salvo al secreto del paso 2.
2. **Guardarla como secreto de GitHub Actions**: en el repositorio, *Settings › Secrets and variables ›
   Actions › New repository secret*, nombre `FOLIO_UPDATE_SIGNING_KEY`, valor: el contenido del `.key`
   (una línea base64). Documentación: https://docs.github.com/en/actions/security-for-github-actions/security-guides/using-secrets-in-github-actions
   Sin este secreto, la publicación sale igual pero sin índice firmado (lo avisa en el registro).
3. **Poner la clave pública en el código**: en `crates/update/src/index.rs`, cambiar el valor de
   `RELEASE_PUBLIC_KEY` (ahora `"PENDIENTE-CLAVE-PUBLICA-DE-FOLIO"`) por la clave pública del paso 1.
   La pública no es secreta. Las versiones compiladas a partir de ese commit ya se actualizan solas; las
   anteriores no (no llevan la clave), así que habrá que instalar a mano una vez.

Comprobar un índice publicado:

```
cargo run -p folio-sign -- verify --public-key <clave pública> folio-update-nightly.json
```

## Pruebas

- `cargo test -p folio-update`: firma válida, inválida, de otra clave y cortada; índice manipulado;
  versión más antigua rechazada; reglas de canal; reanudación tras un corte con un servidor HTTP local;
  tamaño equivocado; redirección a otro host; estado tras reiniciar; la puerta de copias (bloquea si una
  falla, copia antes de instalar); cambio atómico de `Folio.app` y del AppImage; ZIP que intenta salirse
  de su carpeta.
- `crates/update/tests/fixtures/folio-update-nightly.json` es un índice de ejemplo firmado con la clave
  de prueba (`TEST_PUBLIC_KEY`). Su clave privada no existe: se generó, se firmó y se tiró. La app nunca
  confía en la clave de prueba.
- `cargo test -p folio-sign`: crear clave, firmar y verificar.
