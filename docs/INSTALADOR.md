# Instalador propio (Windows) y primer arranque fuera de su sitio (macOS y Linux)

Pedido por el dueño el 2026-12-20: fuera Inno Setup; un instalador con la interfaz de Folio y con Quill de guía. En
macOS, nada de instalador propio: DMG con diseño y «Mover a Aplicaciones» dentro de Folio. En Linux, «Añadir a las
aplicaciones» dentro de Folio. Todo en español e inglés. Maqueta aprobada: `crates/ui/mockup/instalador/` (`index.html`,
`NOTAS.md`); los textos, los gestos de Quill y las pantallas salen de ahí.

Este documento es el contrato entre las piezas. Si algo cambia, se cambia aquí primero.

## Piezas y dueños

| Pieza | Ficheros | Qué hace |
|---|---|---|
| Escena con Quill | `crates/ui/src/mascot/` (movido desde `crates/app/src/quill/mascot/`), `crates/ui/src/guide.rs` | Quill y la escena «paisaje + Quill en la colina + bocadillo + tarjeta» que usan el instalador y Folio |
| Instalador de Windows | `crates/setup/` (`folio-setup`), `crates/i18n/locales/{es,en}/installer.ftl` | Instalar, actualizar, desinstalar; interfaz y modo silencioso |
| Folio: fuera de su sitio | `crates/app/src/relocate.rs`, `relocate/`, `relocate_ui.rs`, `instance.rs`, `main.rs`, `crates/i18n/locales/{es,en}/relocate.ftl` | «Mover a Aplicaciones» (macOS), «Añadir a las aplicaciones» (Linux), `--quit-running`, `--wait-pid`, idioma de `install.json` |
| Empaquetado y CI | `.github/workflows/`, `tools/windows/`, `tools/macos/`, `tools/linux/`, `tools/folio-icons/`, `crates/update/src/apply.rs`, `docs/ACTUALIZACIONES.md`, `docs/FIRMA.md` | Construir y comprobar el instalador, el DMG con diseño, el actualizador con el instalador nuevo |

## Escena con Quill (`folio_ui::mascot`, `folio_ui::guide`)

- `folio_ui::mascot` es el `Mascot` de siempre (motor, poses, gestos, dibujo con resvg), movido sin cambios de
  comportamiento (`crates/ui/src/mascot.rs`, `mascot/engine.rs`, `mascot/render.rs`, con sus pruebas).
  `crates/app/src/quill/mascot.rs` queda como `pub use folio_ui::mascot::*;` para no tocar a quien lo usa.
  `frame_drawn` sigue igual: en una ventana sin el marco de Folio (el instalador) no hace falta llamarlo; sin
  cuenta de fotogramas, Quill no se para solo y se para cuando se suelta su `Entity`.
- `folio_ui::guide::Guide` (una vista, `cx.new(Guide::new)`) dibuja, como la maqueta: el paisaje de Inicio a toda la
  superficie (`hero::Landscape::window_mirrored`: el de siempre visto en un espejo, para que el sol y la luna pasen
  por la mitad izquierda y la tarjeta no los tape), Quill (136 px) de pie en la colina del fondo con su sombra, un
  bocadillo encima con la frase que aparece por palabras y una tarjeta a la derecha (410 px, 20 px de margen, radio
  18, superficie, borde y sombra de los tokens) con el contenido que le da quien la usa. API:
  - `Guide::new(cx)`: Quill dormido, sin bocadillo, de noche.
  - `say(&mut self, text: impl Into<SharedString>, mode: Mode, gesture: Option<Gesture>, cx)`: la frase de antes se
    apaga (140 ms) y la nueva entra por palabras (26 ms entre una y otra, 240 ms cada una); cambia el modo (`Idle`,
    `Writing`, `Thinking`, `Sleeping`…) y lanza el gesto (`Hello`, `Happy`, `Oops`). Texto vacío: sin bocadillo.
    Sueltos: `set_mode(mode, cx)` y `play(gesture, cx)` (la frase se queda).
  - `set_progress(&mut self, p: f32, cx)`: 0 → noche con la luna baja, 1 → mediodía; el sol va a su sitio en 900 ms
    (`guide::hour_of(p)` da la hora del paisaje).
  - `set_look(scene, tint, cx)`: el paisaje (colinas con el acento por defecto; Folio puede pasar el del usuario).
  - `turn(cx)`: pantalla nueva en la tarjeta; su contenido vuelve a entrar con un fundido.
  - `compose(&mut self, card: impl IntoElement, window, cx) -> Div`: la escena entera con `card` dentro de la
    tarjeta. Se llama en cada `render` de la vista dueña: `self.guide.update(cx, |g, cx| g.compose(card, window, cx))`.
    Llena a su padre, que tiene que ser `relative()` y tener tamaño (p. ej. `flex_1().relative()` bajo la barra de
    título); se mide sola, así que Quill pisa la colina esté donde esté. Al `Div` que devuelve se le pueden añadir
    hijos (la versión abajo a la izquierda). La tarjeta no pone relleno ni scroll: los pone el contenido.
  - `quill()` da la `Entity<Mascot>` (p. ej. para el nivel de `Listening`), `line()` la frase actual.
  - Tema (`tokens`) y «Reducir movimiento»: sin desplazamientos, la frase sale entera de golpe y el sol salta; Quill
    habla y hace sus gestos igual (más tranquilos, como en toda la app). La tarjeta sube 14 px al aparecer.
  - Sin textos fijos: todo lo que se lee lo pasa quien la usa (desde `folio-i18n`).
- Para verla: `cargo run -p folio-ui --example guide` (ventana de 780×480 con barra de título; teclas T tema, M
  «Reducir movimiento», Espacio siguiente paso; `FOLIO_GUIDE_LIGHT=1`, `FOLIO_GUIDE_STILL=1`,
  `FOLIO_GUIDE_STEP=<n>`). En Linux se abre también bajo Xvfb.

## Instalador de Windows (`folio-setup`)

Un solo programa para instalar, actualizar y desinstalar. Ventana de 780×480 sin marco del sistema, barra propia
(icono, título, selector de idioma, minimizar, cerrar), escena `Guide`. Pantallas de la maqueta: Bienvenida (o
Actualizar si ya hay uno), Opciones, Folio está abierto, Instalando, Listo, Error, Desinstalar, Desinstalando,
Desinstalado. La identidad (Folio o Folio Nightly) se fija al compilar con `FOLIO_CHANNEL`, igual que `folio.exe`
(`folio_update::channel`).

### Fichero que se publica

`<BASE>-windows-x64-setup.exe` = `folio-setup.exe` + carga útil añadida al final + pie. Se hace en la máquina que
compila:

```
folio-setup.exe --pack <carpeta preparada> --out <BASE>-windows-x64-setup.exe
```

La carpeta preparada es la de hoy (`dist\stage`: `folio.exe`, `folio-meeting-worker.exe`, sus DLL,
`folio-llm-worker.exe`, `llama\`) más `LICENSE.txt` y `THIRD-PARTY-NOTICES.md`. Carga útil: tar comprimido con zstd;
pie: firma mágica, desplazamiento, longitud y SHA-256 de la carga. Al arrancar, el instalador comprueba el SHA-256
antes de nada. Se firma (Authenticode) **después** de empaquetar: la carga queda dentro de lo firmado.

### Línea de órdenes

| Opción | Efecto |
|---|---|
| (ninguna) | Interfaz |
| `--silent` | Sin ventana. Código de salida: 0 bien, 1 error, 2 cancelado, 3 Folio ocupado (grabando) |
| `--relaunch` | Al terminar, abre `folio.exe --updated` |
| `--dir <ruta>` | Carpeta de instalación (por defecto `%LOCALAPPDATA%\Programs\<Título>`) |
| `--desktop-shortcut` / `--no-start-menu` | Accesos directos |
| `--lang es\|en\|ca\|eu\|gl\|pt` | Idioma del instalador |
| `--log <fichero>` | Registro (en inglés, sin datos del usuario) |
| `--uninstall` | Desinstalar (lo que lanza `uninstall.exe`) |

Compatibilidad: las versiones de Folio instaladas con Inno Setup actualizan lanzando el instalador nuevo con
`/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /CLOSEAPPLICATIONS /FOLIORELAUNCH=1`. Se aceptan: `/VERYSILENT` y `/SILENT`
= `--silent`, `/FOLIORELAUNCH=1` = `--relaunch`, `/LOG=<f>` = `--log`; el resto se ignora.

### Lo que deja instalado

- `<dir>\` con lo de la carga, `uninstall.exe` (el mismo programa sin la carga) e `install.json`:
  `{"version": "...", "channel": "main|nightly", "lang": "es", "files": [...], "shortcuts": [...]}`.
- Menú Inicio: `%APPDATA%\Microsoft\Windows\Start Menu\Programs\<Título>.lnk`. Escritorio, si se pide.
- Aplicaciones de Windows: `HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\<AppId>` con los mismos GUID que
  Inno sin `_is1` (`{6F0B1C6E-3C1B-4B7B-9E5E-F0110B4C0001}` Folio, `…0002` Nightly): `DisplayName`, `DisplayVersion`,
  `Publisher`, `DisplayIcon`, `InstallLocation`, `UninstallString`, `QuietUninstallString`, `EstimatedSize`,
  `NoModify`, `NoRepair`.
- Instala en una carpeta hermana y cambia al final; si falla o se cancela, deshace y deja todo como estaba.

### Folio abierto

Antes de copiar: `"<dir>\folio.exe" --quit-running` (ver abajo). Luego espera a que no quede ningún proceso cuyo
ejecutable esté en `<dir>`. Si Folio se niega (código 3: grabando una reunión, copia o importación en curso), pantalla
«Folio está abierto» con reintentar; en silencio, sale con 3.

### Desinstalar

`uninstall.exe` (o `--uninstall`): quita ficheros, accesos directos, la entrada de Aplicaciones, y la asociación
`.foliobackup` y el valor de arranque `Run` **solo si apuntan a esta instalación** (lo mismo que hacía el `[Code]` de
`folio.iss`). Nunca toca la carpeta de datos. Para borrarse a sí mismo se mueve a `%TEMP%` y, al
acabar, deja que un proceso oculto borre esa copia (detalle abajo, en «Detalles de la implementación»).

### Detalles de la implementación (`crates/setup`, 2026-12-20)

- `UninstallString` = `"<dir>\uninstall.exe" --uninstall`; `QuietUninstallString` añade `--silent`. `uninstall.exe`
  sin carga desinstala aunque no lleve `--uninstall` (la carpeta es la suya si tiene `install.json`).
- Borrarse a sí mismo: en vez de relanzarse desde `%TEMP%`, `uninstall.exe` **se mueve** a
  `%TEMP%\folio-uninstall-<pid>.exe` (un programa en marcha se puede renombrar, no borrar), termina todo en el mismo
  proceso (así `uninstall.exe --silent` sale cuando la carpeta ya no está) y deja un `cmd.exe` oculto que borra esa
  copia unos segundos después. Si el renombrado falla (otro volumen), el `cmd.exe` borra el fichero y la carpeta vacía.
- `folio-setup.exe` es un programa de ventana (subsistema Windows): PowerShell no espera a que acabe. En la CI,
  `Start-Process -Wait -PassThru` (y `.ExitCode`). `--pack` y `--help` escriben en la consola que lo lanzó.
- El pie de la carga se busca justo antes de la tabla de certificados (directorio de datos 4 de la cabecera PE),
  con hasta 16 bytes de relleno: se puede firmar después de empaquetar. `uninstall.exe` son los bytes anteriores a
  la carga: queda **sin firmar** aunque se firme el instalador.
- `--quit-running` solo se pide a un `folio.exe` instalado por este instalador (hay `install.json`): uno de Inno no
  lo conoce y se abriría. Antes se esperan 5 s (el actualizador ya está cerrando Folio). Con Folio abierto y sin
  cerrar, «Folio está abierto» mira cada segundo y sigue solo cuando se cierra.
- Orden: cerrar Folio → sitio libre → desempaquetar en la carpeta hermana `.<nombre>.new` → retirar Inno → mover a su
  sitio (lo que había de esta instalación va a `.<nombre>.old`; los ficheros ajenos de la carpeta no se tocan) →
  accesos directos → Aplicaciones. Cancelar se puede hasta retirar Inno.
- Idioma: `--lang`, si no el `language` de `settings.json` de Folio, si no el `lang` de `install.json`, si no el del
  sistema. Registro: `%TEMP%\<Título> Setup\folio.log`; `--log`/`/LOG=` copia ahí el fichero al terminar.
- «Abrir Folio al terminar» (encendido por defecto): al acabar, Quill salta, y a los 2,6 s se abre Folio y se cierra
  el instalador. Con `--relaunch` (sin `--silent`) lo abre con `--updated`.
- Pruebas fuera de Windows (`sys::fake`): `FOLIO_SETUP_FAKE=<carpeta>`; dentro, `free-bytes` (sitio libre),
  `folio-busy` y `running.txt` (Folio abierto y negándose). `FOLIO_SETUP_THEME=light|dark`, `FOLIO_SETUP_FAKE_REDUCE=1`,
  `FOLIO_SETUP_TEST_PICK_DIR=<carpeta>` (sin el selector del sistema), `FOLIO_SETUP_FAKE_SLOW=<ms por MB>` (solo debug)
  y `FOLIO_SETUP_ZSTD_LEVEL` (`--pack`, 19 por defecto).

### Paso desde Inno Setup

Si existe `…\Uninstall\<AppId>_is1`, se ejecuta su `unins000.exe /VERYSILENT /SUPPRESSMSGBOXES /NORESTART`, se espera a
que su carpeta desaparezca y se instala como nuevo en la misma carpeta, con los mismos accesos directos. Los datos no
se tocan.

### Idioma

Por defecto, el del sistema (inglés si no es español: `folio_i18n::system_lang`). Si Folio ya está instalado y tiene
idioma guardado, ese. Selector en la barra. El elegido va a `install.json` (`lang`) y Folio lo toma como idioma
inicial si aún no tiene uno guardado.

## Lo que pone Folio (`folio-app`)

Ficheros: `relocate.rs` (tipos, línea de órdenes del traslado, idioma de `install.json`, comparación de versiones),
`relocate/{macos,linux,none}.rs` (lo de cada sistema; Windows y otros: nada que trasladar, por diseño), `relocate_ui.rs`
(pantallas), `instance.rs` (cerrar y esperar), textos en `crates/i18n/locales/{es,en}/relocate.ftl`.

### Línea de órdenes

- `folio --quit-running [--data-dir <d>]`: pide a la instancia de esa carpeta de datos que se cierre y espera la
  respuesta (hasta 30 s). Sale con 0 si se cerró o no había ninguna, 3 si se negó (reunión grabando, copia de seguridad,
  importación o exportación en curso: la misma comprobación que el actualizador, `updates::busy_from`), 1 si no contestó o
  no se cerró a tiempo. Windows: `WM_FOLIO_QUIT` a la ventana de la bandeja y `WM_FOLIO_QUIT_STATUS` para leer la respuesta
  (la ventana solo encola `Cmd::QuitIfIdle`; la app contesta desde su turno); macOS y Linux: la línea `quit` por el socket de
  la instancia, con respuesta `ok` o `busy` en la misma conexión, y después espera a que el socket deje de contestar. La
  instancia sale como al elegir «Salir» de la bandeja pero sin preguntar por la reunión (si hay una, se niega).
- `folio --wait-pid <pid>`: antes de reclamar la instancia única, espera (hasta 30 s) a que ese proceso termine.
- `--relocated` y `--eject <volumen>`: los pone el traslado a la copia nueva (ver abajo). `--eject` solo vale con
  `/Volumes/<nombre>`.
- Al arrancar, si no hay idioma guardado y hay `install.json` junto al ejecutable con `lang`, se guarda ese
  (`relocate::language_to_store`, en `main`).

### Fuera de su sitio (macOS y Linux)

Se muestra al arrancar, **antes** del primer uso o de abrir la libreta (`FolioApp::offer_relocate`, llamada al final de
`FolioApp::new`; la vista es un telón sobre toda la ventana, `Security::relocate`), si hay candidato y «Ahora no» no se eligió
para esta versión (`Settings::relocate_declined`, ajustes globales). Nunca con `--background`. «Empezar» deja seguir el
arranque normal.

- Interfaz de `relocate.rs`: `candidate() -> Option<Candidate>`, `existing() -> Option<Existing>` (otra copia ya instalada y
  su versión), `relocate(&Candidate, progress) -> Result<Relaunch>`, `open_existing(&Candidate)`, `arrival()`, `after_arrival()`.
- **macOS**: candidato si el `.app` está en `/Volumes/…` (salvo `/Volumes/<disco>/Applications`), en una ruta
  `/AppTranslocation/` o en `~/Downloads`. Destino: la copia de este mismo `CFBundleIdentifier` ya instalada (en
  `/Applications` o `~/Applications`), si no `/Applications` si se puede escribir, si no `~/Applications`. Copia con
  `/usr/bin/ditto` a un hermano oculto y lo pone con el cambio atómico del actualizador (`apply::swap_dirs`), sin dejar nunca
  medio instalado; abre la copia con `open <app> --args --wait-pid <pid> --relocated [--eject /Volumes/<disco>]` y sale; la
  copia nueva enseña «Listo» y ejecuta `hdiutil detach` en segundo plano (hasta 6 intentos; si no puede, solo lo registra).
  Si lo instalado es igual o más nuevo: «Abrir el de Aplicaciones». **Solo compila** en un Mac; la parte pura (rutas, plist,
  destino, cambio atómico con `cp` en vez de `ditto`) tiene pruebas que corren en Linux.
- **Linux**: candidato si `$APPIMAGE` existe, es absoluta y no está en `~/Applications`. Copia a
  `~/Applications/<Título>.AppImage` (por un `.part` oculto y `rename`, 0755), escribe
  `$XDG_DATA_HOME/applications/<id>.desktop` (`Name`, `Comment`, `Comment[es]`, `Exec` con `%f`, `MimeType`,
  `X-Folio-Version`), iconos PNG en `icons/hicolor/<n>x<n>/apps/` (16 a 512) y el tipo `.foliobackup` (el mismo paquete MIME
  de `file_assoc.rs`), y abre la copia con `--wait-pid <pid> --relocated` y `APPIMAGE` apuntando a ella. La versión
  instalada se lee de `X-Folio-Version`. Probado en Linux bajo Xvfb (ver abajo).
- **Windows y otros**: `none.rs`, nada que trasladar; lo hace el instalador.
- Nunca se borra el fichero que el usuario descargó. Si algo falla: pantalla de error con «Reintentar» / «Ahora no».
- Ajustes › Actualizaciones (`update_ui.rs`): una fila «Mover a Aplicaciones» / «Añadir a las aplicaciones» mientras la
  copia siga fuera de su sitio, también tras «Ahora no».
- El botón de idioma de la tarjeta cambia el idioma de Folio en caliente (se guarda como ajuste global) y Quill lo comenta.
- `FOLIO_TEST_RELOCATE=mac|linux[:older|:newer|:same]` (solo debug): finge ser candidato para ver las pantallas en cualquier
  sistema; el sufijo finge una copia ya instalada más antigua, más nueva o igual. En `mac` (y en `linux` sin `$APPIMAGE`
  válido) no hace nada destructivo: el progreso es inventado y la vista pasa a «Listo» sin cerrarse. Con `linux` y un
  `$APPIMAGE` válido el flujo es el real.
- Pendiente (dicho, no diseñado): con una copia más antigua ya **en marcha** en Aplicaciones, el cambio atómico se hace igual
  (como el actualizador) pero no se le pide que se cierre antes; y el `.desktop` de Linux no se refresca si el actualizador
  cambia el AppImage en su sitio (la versión que guarda se queda en la de la instalación).

## Empaquetado

- `release.yml` (Windows), en este orden: programas de `dist\stage` firmados (si hay secretos) · `cargo build --release -p
  folio-setup` con el mismo `FOLIO_CHANNEL`/`FOLIO_VERSION` · `folio-setup.exe` firmado · `LICENSE` como `LICENSE.txt` y
  `THIRD-PARTY-NOTICES.md` a `dist\stage` · `folio-setup.exe --pack dist\stage --out <BASE>-windows-x64-setup.exe` · el
  resultado, firmado. «Check the installer» instala con `--silent --log`, comprueba ficheros (con `uninstall.exe` e
  `install.json`: versión, canal e idioma), acceso directo, entrada nueva (y que no haya `_is1`), versión e icono de
  `folio.exe`, workers, arranca Folio 20 s, `--autostart on`, **actualiza con Folio abierto** (`--silent --relaunch`: sale
  con 0, el Folio viejo se cierra por `--quit-running` y vuelve a abrirse), prueba la **compatibilidad** con
  `/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /CLOSEAPPLICATIONS /FOLIORELAUNCH=1`, y desinstala con `uninstall.exe
  --silent` esperando a que desaparezca la carpeta y comprobando que no queda nada.
- `release.yml` (macOS): `pip install dmgbuild==2.0.0` en un entorno virtual y `tools/macos/dmg.sh`: el fondo se dibuja con
  `cargo run -p folio-icons --features dmg -- dmg-background <carpeta> --version <v>` (`tools/folio-icons/src/dmg.rs`:
  paisaje de noche, título, flecha, Quill quieto de `folio_ui::mascot` y el bocadillo en los dos idiomas, con las fuentes de
  Folio; `background.png` 660×420 y `background@2x.png` 1320×840), se juntan en un TIFF con `tiffutil -cathidpicheck` y
  `tools/macos/dmg_settings.py` coloca la ventana (660×420), los iconos de 104 px (centros en (182,148) y (478,148)), el
  enlace a Aplicaciones y el icono del disco (`folio.icns`). `LICENSE` y `THIRD-PARTY-NOTICES.md` van dentro de
  `Folio.app` (`bundle.sh`), no sueltos en el disco. La comprobación monta la imagen y mira `.DS_Store`, el fondo, el
  icono del volumen y el enlace. `Info.plist` declara `es` y `en` (`CFBundleLocalizations`). Firma y notarización, como
  estaban. La CI de siempre (`ci.yml`, Linux) dibuja el fondo y lo deja como artefacto `dmg-background` para verlo sin
  Mac.
- Linux: `folio.desktop` (`Comment` en inglés, `Comment[es]`) y `folio.metainfo.xml` (resumen y descripción en inglés, con
  `xml:lang="es"` para el español).
- Actualizador (`crates/update/src/apply.rs`): una instalación de Windows es la del instalador si junto a `folio.exe` hay
  `install.json` y `uninstall.exe` (o el `unins000.exe` de Inno, de las de antes). Lanza el instalador nuevo con
  `--silent --relaunch`.
- CI (`ci.yml`, `tools/ci/scope.sh`): `folio-setup` es un paquete más del espacio de trabajo y se compila y prueba en los tres
  sistemas (en macOS y Linux entra en la lista de paquetes cuyas pruebas se ejecutan).
- `tools/windows/folio.iss` desaparece; `tools/windows/nightly.ps1` usa el instalador nuevo (sin Inno ni winget);
  `docs/FIRMA.md` dice qué se firma ahora.

**Lo que el empaquetado supone de `folio-setup`** (si cambia, cambiar aquí y en `release.yml`): `--pack` acepta una carpeta y un
`--out`; `--silent --log <f>` sale con 0 al instalar en `%LOCALAPPDATA%\Programs\<Título>`; `--silent --relaunch` con Folio
abierto lo cierra con `folio --quit-running` (sin `--data-dir`, o sea la carpeta de datos por defecto) y lo abre con
`--updated`; `install.json` lleva `version` (la mostrada, p. ej. `0.2.0-nightly.…`), `channel` (`main` o `nightly`) y `lang`;
la entrada de Aplicaciones lleva `DisplayName` (el título), `DisplayVersion` (la versión mostrada), `InstallLocation`,
`UninstallString` y `QuietUninstallString`; `uninstall.exe --silent` sale con 0 y la carpeta desaparece en menos de un
minuto. Y una cosa de firma: el instalador publicado se firma **después** de añadir la carga, así que el pie (firma mágica,
desplazamiento, longitud, SHA-256) ya no está al final del fichero (Authenticode añade su tabla de certificados detrás):
el lector del pie tiene que buscarlo antes de esa tabla (directorio de datos 4 de la cabecera PE).

## Qué se puede probar y dónde

- Aquí (Linux, Xvfb): el instalador con un sistema simulado (`FOLIO_SETUP_FAKE=<carpeta>`: instala en esa carpeta y
  escribe lo que haría en el registro y los accesos directos en ficheros de texto), sus pantallas, idiomas y temas; la
  lógica de carga útil, deshacer y desinstalar; «Añadir a las aplicaciones» de Linux de verdad.
- Solo en CI: instalar y desinstalar de verdad en Windows (`release.yml`), el DMG en macOS.
- Solo el dueño: el instalador con ratón en su PC, el paso desde la versión instalada con Inno, «Mover a Aplicaciones»
  en su Mac.
