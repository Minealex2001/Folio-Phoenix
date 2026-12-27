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
   con el motor de copias de siempre, en `<carpeta de copias>/Antes de actualizar a <versión>` (`Before updating to <versión>` en una
   instalación en inglés; ver «Idiomas» en `CLAUDE.md`). Las
   cifradas siguen cifradas (las que no están abiertas se copian «selladas», byte a byte). Si una sola
   falla, no se instala nada.
6. **Aplicar** («Reiniciar para actualizar»). Nunca durante una reunión, una copia de seguridad o una
   importación/exportación. Justo antes, el archivo se vuelve a comprobar.
   - Windows: se ejecuta el instalador propio de Folio (`crates/setup`, `docs/INSTALADOR.md`) en silencio,
     para el usuario (`--silent --relaunch`), con el archivo abierto sin permiso de escritura para nadie
     desde la comprobación hasta que arranca. El instalador pide a Folio que se cierre
     (`folio --quit-running`), copia, y vuelve a abrirlo (`folio.exe --updated`) al terminar. Las
     versiones viejas, instaladas con Inno Setup, mandan sus opciones de siempre
     (`/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /CLOSEAPPLICATIONS /FOLIORELAUNCH=1`): el instalador nuevo
     las entiende, así que pueden actualizar a una versión hecha con él (`release.yml` lo comprueba).
     Una instalación es «del instalador» si junto a `folio.exe` hay `install.json` y `uninstall.exe` (o el
     `unins000.exe` de Inno Setup, de las de antes).
   - macOS: se descomprime el nuevo `Folio.app` junto al actual, se comprueba su identificador y se
     cambian las dos carpetas de un golpe (`renamex_np` con `RENAME_SWAP`). Folio se reabre solo.
   - Linux: el nuevo AppImage se copia junto al actual (comprobando el hash al copiar) y se renombra
     encima. Folio se reabre solo.
   - Una copia que no vino del instalador (una compilación suelta, `cargo run`) lo dice y no se toca.

## Nightly hecha en el PC (solo Windows)

`tools\windows\nightly.ps1` hace en el PC lo mismo que el job `windows` de `release.yml`: `folio.exe`
con `FOLIO_CHANNEL=nightly` y la versión `<Cargo.toml>-nightly.<hora del commit en UTC>`, el trabajador
de reuniones, el motor de Quill y el instalador propio (`folio-setup --pack`), en `target\nightly`. No firma
nada, no publica nada ni hace índice: se instala a mano. `-Instalar` lo instala sin preguntas (en
`%LOCALAPPDATA%\Programs\Folio Nightly`, con sus datos en `FolioNightly`) y comprueba la versión, el
trabajador y el motor; `-Abrir` lo abre después. Ya no hace falta Inno Setup ni winget. Como lleva el mismo nombre que la Nightly de GitHub del mismo commit, el actualizador la
reemplaza en cuanto salga una Nightly más nueva.

```
pwsh -NoProfile -File tools\windows\nightly.ps1 -Instalar
```

## Android (2026-12-26)

Mientras Folio no esté en una tienda, el teléfono se entera por el mismo índice firmado (plataforma `android-aarch64`).

- Núcleo: `crates/mobile/src/update.rs` sobre `folio-update`. Interfaz: `Renew.kt` y `ui/Renew.kt`.
- Mira al abrir Folio, cada seis horas con la app cerrada (`Meanwhile.kt`) y a mano en Ajustes › Actualizaciones. Lo dice en Inicio,
  en Ajustes y con un aviso del sistema, uno por versión.
- Descarga el APK, comprueba tamaño y SHA-256 y que esté firmado con la misma clave que la app instalada, y abre el instalador de Android.
  La primera vez, Android pide permiso para instalar aplicaciones desde Folio. Con una reunión grabándose no se instala.
- **Solo funciona con la clave de firma fija** (`FOLIO_ANDROID_KEY`, `docs/FOLIO_MOVIL.md`, «Firma»). Sin ella el APK se publica, pero el índice
  no lo anuncia: Android no instalaría una Nightly encima de otra firmada con otra clave.
- Una compilación hecha a mano (`0.1.0-nightly`, sin fecha) no se actualiza. Instalada desde Google Play, tampoco: el permiso
  `REQUEST_INSTALL_PACKAGES` hay que quitarlo antes de subirla allí.
- Falta: la copia de seguridad antes de un cambio de formato de la libreta, que en Android todavía no existe.

## El servidor (2026-12-27)

`folio-cloud` mira igual que Folio y con la misma pieza (`folio-update` sin la función `backups`; `crates/cloud-server/src/home/web.rs`): un servidor
Nightly busca en Nightly; uno Beta o estable, en esas dos. Tiene listas propias en `update-index`, `folio-cloud-update-<canal>.json` (plataformas
`cloud-linux-x86_64`, `cloud-linux-aarch64` y `cloud-windows-x86_64`), que se firman solo cuando se publican sus ficheros: una Release de otros sistemas
no lo anuncia. Avisa y enseña dónde descargar; no se actualiza solo. Una vez al día, y con «Buscar» en Ajustes › Versión del panel.

## La clave de firma (hecha el 2026-12-11)

- La pareja de claves se generó el 2026-12-11 en el entorno del agente en la nube, a petición del dueño.
  Clave pública (id `d3de65aed1688543`), ya en `RELEASE_PUBLIC_KEY` (`crates/update/src/index.rs`):
  `DLh9Z349sFrmJvV7MvEziN8g3PZIbssgunA8qvUJeu8=`.
- La clave privada **no está en el repositorio ni en ningún registro**. Su único sitio previsto es el
  secreto de GitHub Actions `FOLIO_UPDATE_SIGNING_KEY` (*Settings › Secrets and variables › Actions*,
  https://docs.github.com/en/actions/security-for-github-actions/security-guides/using-secrets-in-github-actions).
  GitHub no deja leer un secreto una vez guardado: si hiciera falta firmar fuera de Actions, se cambia
  de clave (nueva pareja con `folio-sign keygen`, nueva pública en el código y nuevo secreto). Las copias
  instaladas con la clave anterior tendrían que reinstalarse a mano una vez.
- Sin el secreto, las versiones se publican igual pero sin índice firmado (lo avisa el registro de la
  publicación) y las apps instaladas no las ven.
- Las versiones compiladas antes de que existiera la clave pública no se actualizan solas: dicen que
  hay que descargar la nueva y abren la página de versiones. Se instala a mano una vez.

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
