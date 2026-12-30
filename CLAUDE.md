# Folio — reescritura en Rust (carpeta `Octavo`)

Este fichero es la memoria del proyecto para Claude. Recoge lo acordado con el dueño hasta el 2026-12-10
(commit `5ecbad8`). Manténlo al día cuando cambie algo de lo que dice.

## Qué es

- Folio es una app tipo Notion. La original está en Flutter (`E:\Repositories\Folio\FolioApp`) y se está
  reescribiendo entera en **Rust + GPUI 0.3.0**, aquí, en `E:\Repositories\Folio\Octavo`.
- Solo escritorio por ahora, pero **para Windows, macOS y Linux** (el dueño lo recordó el 2026-12-10: «nos
  estamos centrando mucho en Windows, pero la app también está para macOS y Linux»). Se desarrolla y se
  prueba en Windows 11; «hecho» significa que funciona bien en el PC del dueño **y** que no cierra la puerta
  a los otros dos sistemas:
  - Nada de API de Windows fuera de un módulo con `#[cfg(windows)]` detrás de una interfaz propia (como
    `tray.rs`, `instance.rs`, `autostart.rs`, `crates/meeting/src/sys.rs`). El resto del código no sabe en
    qué sistema está.
  - **Tiene que funcionar todo en los tres sistemas** (dueño, 2026-12-10, tajante: ocultar una opción en
    macOS porque no está hecha no vale). Cada función de sistema se implementa en Windows, macOS y Linux
    detrás de su interfaz. Si una no está hecha todavía en un sistema, se dice como pendiente, no se
    presenta como diseño. Nunca `todo!()` ni paneles que revientan.
  - No hay Mac ni Linux para probar: de lo de esos sistemas se informa siempre con una de tres etiquetas,
    «solo compila», «probado en CI» (diciendo qué se ejecutó) o «sin hacer». Nunca «funciona» por compilar.
  - Rutas con `dirs`/`std::path`, nunca `%APPDATA%` ni barras a mano; sin dar por hecho `.exe`, registro,
    `tar.exe`, PowerShell ni Vulkan (en macOS es Metal).
  - Estado (2026-12-10): la CI (`.github/workflows/ci.yml`, repositorio público, ejecutores gratuitos)
    compila, prueba y arranca Folio en Windows, macOS y Linux en cada envío a `master` o `ci/**`, y deja
    `Folio.app` (sin firmar) y el binario de Linux como artefactos. En macOS y Linux están escritos, «solo
    compila» hasta que el dueño lo pruebe en su Mac: bandeja (`tray-icon`: barra de menús / StatusNotifierItem),
    instancia única (socket Unix, lleva una ruta de fichero), arranque con la sesión (LaunchAgent / XDG),
    avisos (`notify-rust`), atajos con Cmd en macOS (`keys::cmd!`: gpui 0.3.0 no acepta `secondary-` en
    `KeyBinding::new`), audio del sistema (cpal: process tap en macOS 14.6+, PipeWire en Linux), motor de
    reuniones con Metal y `tools/macos/bundle.sh` (`Folio.app`, Info.plist con permisos y el tipo
    `.foliobackup`), `tools/linux/install.sh` (lanzador y tipo MIME). Desde el PR #3 (`cloud/plataformas`):
    ocultar y minimizar a la bandeja/barra de menús (macOS `orderOut:`, X11 retirada ICCCM; en Wayland se
    minimiza porque xdg-shell no oculta), textos por sistema en `wording.rs` (una prueba falla si un texto
    escribe «bandeja», «Windows», «Explorador» o «Ctrl» a mano), GPU Metal en el worker, asociación de
    `.foliobackup` registrada al arrancar en Linux (AppImage) y `tools/ci/smoke.sh` (segunda instancia,
    autoarranque, copia hasta el flujo de restaurar y, en X11, ventana oculta y vuelta a mostrar). Sin hacer
    en macOS: guiones de `tools/ui-test`. Firma y notarización: preparadas, sin certificados
    (`docs/FIRMA.md`). PR #2 (`cloud/distribucion`): los tres instaladores se instalan y arrancan en CI
    (`release.yml`), el de Windows con el trabajador de reuniones; icono provisional de una sola fuente
    (`assets/icon/folio.svg`, `tools/folio-icons`); versión del `Cargo.toml` del espacio de trabajo en
    nombres, Info.plist y recurso de versión de `folio.exe`; `SHA256SUMS` y notas de versión. Icono de macOS (2026-12-14):
    `tools/macos/icons.sh` añade un `Assets.car` (Icon Composer, `actool` de Xcode 26+) para macOS 26+;
    cada Nightly tiene su propio `CFBundleVersion`; la CI (`macos-icon`) pide a macOS el icono en macOS 26
    y 27, solo cuando cambian ficheros del icono o a mano. La baldosa gris que vio el dueño en macOS 27 no se reproduce en CI: sin confirmar en su Mac.
- «Octavo» es solo el nombre de la carpeta. Todo lo demás se llama Folio: crates `folio-core`,
  `folio-store`, `folio-ui`, `folio-app`, `folio-meeting`, `folio-meeting-worker`, el binario y los textos.
- El plan y las decisiones están en `docs/PLAN_MIGRACION.md` (en español). Léelo antes de proponer fases y
  actualízalo con cada entrega o decisión.
- El dueño escribe en español: respóndele en español. La interfaz de la app está en **seis idiomas** (ver «Idiomas»).

## Reglas de seguridad (no negociables)

- **`%APPDATA%\Folio` son las libretas reales del dueño** (app antigua; incluye notas de trabajo). Solo
  lectura, solo para importar o copiar a una carpeta temporal. Nunca escribir, renombrar ni borrar allí.
  Nunca mostrar títulos de páginas ni texto de notas.
- Los datos de la app nueva van en `%LOCALAPPDATA%\FolioDev` (debug). En pruebas y agentes, siempre una
  carpeta temporal con `--data-dir`.
- **`FolioApp` no se modifica.** Es referencia de solo lectura. Única excepción: una limpieza de
  `FolioApp/docs/FEATURES.md` que quedó sin commit para que el dueño la revise.
- **Automatización de ventanas:** localizar la ventana solo por el PID del proceso que tú lanzaste
  (`Start-Process -PassThru`); usar solo `PostMessage` y `PrintWindow`. Nunca `SendInput`, `keybd_event`,
  `SetForegroundWindow`, `AttachThreadInput` ni `SetKeyboardState`. Nunca buscar ventanas por título o
  nombre de proceso (la app Flutter del dueño también se llama `folio.exe`). Matar solo PIDs propios,
  comprobando la ruta del ejecutable. No tocar el portapapeles del dueño.
- **Audio:** nunca guardar, transcribir ni mostrar nada capturado del micrófono o del audio del sistema del
  dueño. Pruebas de dispositivo de pocos segundos, solo niveles, y se descarta el búfer. Las pruebas de
  transcripción, con audios sintéticos generados por ti (TTS).
- **Instalaciones y descargas:** fuentes oficiales, ámbito de usuario; parar si pide elevación de
  administrador. Sin cambios permanentes en el PATH. No enviar datos del dueño a ningún sitio.
- **Git:** el remoto `origin` es `Minealex2001/Folio-Phoenix` en GitHub (creado el 2026-12-10 a petición del dueño; **el dueño lo hizo público** ese mismo día para que las compilaciones de GitHub no costaran: todo lo que se sube lo puede leer cualquiera, así que nada de secretos, datos del dueño, rutas con datos personales ni audios o transcripciones reales en commits, ni en mensajes de commit, ni en registros de CI). `master` está protegida en GitHub (comprobado el 2026-12-14: «Changes must be made through a pull request»): el trabajo terminado va en una rama corta (`ci/<tema>` para CI y herramientas) con su PR a `master`, que fusiona el dueño. Las ramas de agentes locales no se suben. Excepción (dueño, 2026-12-10): los agentes en la nube entregan en ramas `cloud/<tema>` con su PR; no se fusionan solas, las revisa el dueño. Cada subida a `cloud/**` genera instaladores como artefactos de la compilación, sin publicarlos; la Nightly pública sale solo de `master`. Nunca `--force`. No cambiar la visibilidad del repositorio.

## Cómo quiere trabajar el dueño

- **Nada de cascarones.** Una función solo cuenta como entregada cuando funciona de principio a fin en su
  PC. No se entrega interfaz sin su núcleo (motor, datos). Si una etapa es solo preparación, no aparece en
  la navegación y se describe como preparación. (Reuniones se entregó una vez sin motor de audio y lo
  rechazó con razón.)
- **Calidad antes que cantidad.** El 2026-12-10 dijo «siento que estamos bajando en calidad» tras
  encontrar fallos básicos (Ajustes sin scroll, selector de dispositivos falso, ventana flotante rota).
  Antes de dar algo por hecho hay que **usar cada control en la app**, no revisarlo solo por capturas. Si
  un agente avisa de que algo no funciona en la prueba, es un fallo hasta demostrar lo contrario.
- **Subagentes:** delegar la implementación en modelos más baratos. **Nunca Fable en un subagente**: pasar
  siempre `model` explícito, `sonnet` por defecto y `opus` como máximo. Paralelizar por módulo; tú defines
  antes las interfaces y a quién pertenece cada fichero; cada agente compila pronto y a menudo. Pedir
  estado a los agentes en marcha en vez de decir que no se ve. El dueño dio permiso expreso (2026-12-10) para que los agentes y tú leáis documentación en internet, y lo prefiere a que algo salga mal por no consultarla: antes de fiarse de la memoria para una API, un formato o un sistema que no se puede probar aquí, leer la fuente oficial y citarla. Sin enviar nada del dueño en las peticiones. Pueden usar internet para documentación
  oficial. Los arreglos pequeños y de calidad los haces tú directamente.
- **Mira primero la app antigua.** Antes de un mockup, una decisión o un encargo sobre un área, leer cómo
  lo hace Flutter: `FolioApp/docs/FEATURES.md` (unas 3.100 líneas, secciones numeradas; algunas duplicadas
  con la codificación rota, usar la copia limpia) y el código. El inventario del plan es solo una lista de
  nombres. Hay resúmenes por área en `docs/referencia/`. Si se propone algo distinto, decir qué hace la
  antigua.
- **Mockup primero** para pantallas nuevas; el dueño lo valida antes de generar interfaz a escala.
- **Las maquetas salen de la app real** (capturas y código actual), nunca de maquetas antiguas ni de un diseño inventado.
- **Textos de interfaz cortos:** la frase mínima, sin párrafos que expliquen.
- **Preguntar antes de cambiar** algo que contradiga lo que el dueño ha pedido, aunque el plan diga otra cosa (2026-12-22).
- **Las animaciones son un requisito**, no un adorno: todo componente o pantalla nueva llega con su
  movimiento (entrada, salida, cambios de estado, selección) y respeta «Reducir movimiento».
- Se impacienta con esperas largas en silencio: avisos breves de progreso.
- Informar con honestidad: decir qué se probó, qué no y qué queda verde.

## Interfaz

- Sistema de diseño: `crates/ui` (`folio-ui`). Tokens en `src/tokens.rs`, reglas en `DESIGN.md`, mockup
  aprobado en `mockup/Main.dc.html`; mockups por área en `crates/ui/mockup/` (`kanban`, `calendario`,
  `reuniones`).
- Aspecto aprobado: superficies casi negras, acento verde musgo (elegible), títulos de página con serifa
  (opción serif/sans), barra lateral densa, tira de pestañas, propiedades de página en una línea, panel
  derecho con barra de iconos en el borde (Esquema, con «Enlaces» plegado al pie, e Historial; el grafo es solo el de la libreta, dueño, 2026-12-24 y 25), barra de estado inferior.
- **Ventana** (maqueta `crates/ui/mockup/ventana/`, aprobada entera el 2026-12-15; detalle en el plan): menú de cuatro
  (Inicio, Tareas, Calendario, Reuniones), sin «Notas» ni «Quill», en iconos (por defecto) o en lista, a elegir en
  Ajustes › Apariencia y en el primer uso (`folio_ui::sidebar_nav`). **Quill, en un solo sitio** (`quill/corner.rs`):
  botón flotante por defecto o al pie de la barra derecha en las páginas, a elegir (`CornerPrefs::in_rail`). No volver
  a ponerlo en el menú, las pestañas ni como icono de panel. Al dueño le gusta dar opciones al usuario en el aspecto.
- **Cabecera de Inicio** (`folio_ui::hero`, `home_header.rs`, `home_image.rs`): paisaje que sigue la hora real, con escena,
  color, movimiento e imagen propia (copia sin cifrar en `<datos>/home/`). **Controles:** en los hechos a mano,
  `folio_ui::tap(id)` en vez de `div().id(id)` (hover y pulsado animados); en listas largas, hover instantáneo. Regla en
  `DESIGN.md`, «Movimiento de los controles».
- **Ajustes por libreta** (dueño, 2026-12-19, `notebook_prefs.rs`): bloqueo automático y al minimizar, «Grabar sin
  preguntar» y sus calendarios, proveedores en la nube aceptados por Quill, «Aprender de» y servidores MCP externos en uso.
  Se guardan en la libreta (kv `settings.notebook`); los ficheros globales guardan el valor de partida de una libreta
  nueva. En Ajustes llevan la marca «Solo esta libreta» (`notebook_prefs::chip`). Lo demás es global.
- **Secciones por libreta** (dueño, 2026-12-19, como los teamspaces de Notion; detalle en el plan): una sección es una
  página de primer nivel con `isSection` (`crates/store/src/sections.rs`). Con secciones, ninguna otra página va en la
  raíz (`create_page(None)` va a la primera sección). Importar de Notion: cada teamspace, una sección o su libreta.
- **Barra de título y menús propios** (dueño, 2026-12-19, maqueta `crates/ui/mockup/marco/`; detalle en el plan): la tira de
  pestañas es la barra de título en los tres sistemas (`titlebar.rs`, `window_frame.rs` para el marco de Linux). Un solo
  menú (`app_menu.rs`): barra de menús y Dock en macOS, botón «≡» (y F10) en Windows y Linux. Entradas nuevas del menú
  van ahí, no en otro sitio. Sin probar en la app con ratón; macOS y Linux «solo compila».
- Los controles que vayan abajo a la derecha dejan sitio a Quill (`Look::button_width`, `corner_height`).
- **Tamaño** (dueño, 2026-12-24): «Compacto», «Normal» (de serie en todas partes) y «Grande», en Ajustes › Apariencia
  (`folio_ui::Density`). Toda medida sale de los tokens; un `px()` fijo que contenga texto se queda corto en «Grande»: probarlo ahí.
  Lo que decide si algo cabe mira `Tokens::plain_width`, no el ancho de la ventana. La barra lateral y el panel derecho se
  ensanchan por el borde (`side_resize.rs`): su ancho es `t.sidebar` / `t.side_panel`; `sidebar_width` es solo una medida.
  Menú y panel derecho con nombres, opcionales; de serie solo en la web. Un título que se corta lleva el entero en un `Tooltip`.
- **Menos ventanas emergentes** (dueño, 2026-12-24: «como que bloquea el uso de la aplicación»): lo nuevo va en una pestaña, en el panel derecho o en su propia
  fila; maqueta aprobada: `crates/ui/mockup/sin-ventanas/`. Hecho: «Libretas» es una pestaña (`cloud/notebooks_page.rs`; el menú solo elige), Ajustes también (`MainView::Settings`; 2026-12-25; en una ventana estrecha, primero la lista y luego la página) y «Compartir» va en el panel derecho (`TAB_SHARE`). Lo que se deshace, con aviso y «Deshacer»; lo que no, en su fila. Sin páginas abiertas se ve Inicio, nunca una página vacía (`show_main`).
  En su fila, `ask::ask_row`; junto al puntero, `Dialog::beside`; un flujo entero, en la columna derecha con `ask::aside` y su `ask::Flow` (una a la vez, Esc la cierra). `Dialog` centrado solo para
  contraseñas, cuenta, permisos, borrados de la nube, invitaciones y avisos de fallo.
- **Estado abajo, una sola palabra** (dueño, 2026-12-24): «Sincronizado» si la libreta está en la nube, «Guardado» si solo está en el equipo; nunca las dos.
- La barra de formato sale al seleccionar texto; la fija es opcional (Ajustes › Editor).
- Lo que siempre está en marcha tiene sitio fijo: reproductor (pie de la barra lateral), píldora de reunión
  en curso (tira de pestañas), presencia y compartir, cuenta, sincronización y avisos (barra de estado),
  integraciones (pestaña Apps).
- **Web y móvil** (2026-12-20): plan y preguntas abiertas en `docs/PLAN_WEB_MOVIL.md`; la sincronización va antes que ninguna
  de las dos. Web (`crates/ui/mockup/web/`): es Folio de escritorio en el navegador, con más o menos funciones. Móvil: el dueño
  eligió la segunda versión (`crates/ui/mockup/movil/index.html`): las cuatro secciones arriba y deslizables, árbol y panel de
  página como cajones, barra inferior de herramientas configurable (Árbol, Buscar, «+», Pestañas, Quill), paleta al tirar hacia
  abajo, barra del editor según el bloque. La primera (`v1.html`, cinco pestañas abajo) está descartada.
  Tableta y lápiz: maqueta `crates/ui/mockup/tableta/` (aprobada, 2026-12-27; horizontal = escritorio con los dedos,
  vertical = riel de iconos, por debajo de 600 px la del teléfono), hecha en Android, y bloque «Dibujo» con lápiz en tableta y teléfono (sin hacer; también en
  `movil/`, pantalla «Dibujo»); el motor de tinta de las maquetas está copiado en las dos y tiene que seguir igual. Detalle y
  preguntas en el plan, § 6.
- **Folio Cloud** (2026-12-20; plan en `docs/PLAN_FOLIO_CLOUD.md`, pagos en `docs/INVESTIGACION_PAGOS.md`). Decidido por el dueño:
  servidor nuevo en Rust (`folio-cloud`, SQLite, ligero) en `api.folio.com.es`; CRDT también para la estructura (base de la
  issue #59 primero); cuenta con **correo + passkey, sin QR**; **todo de extremo a extremo**, también las libretas sin
  contraseña: clave de cuenta que abren la passkey (PRF), la contraseña de cifrado (OPAQUE, obligatoria al crear la cuenta), la clave de recuperación o un
  dispositivo con sesión (código + PAKE); el correo devuelve la cuenta, no las claves; las libretas con contraseña piden además
  la suya. El servidor nunca guarda una clave con la que pueda abrir nada. Se sincronizan
  memoria, chats e índice de Quill (el audio de reuniones solo si se activa); relleno de tamaños; sincronizar con la libreta
  bloqueada (opcional). Sin passkeys: código al correo o desde un dispositivo con sesión. Planes Gratis, Personal, Estudiante,
  Familiar (6 cuentas) y Teams; **en el móvil no se paga ni se gestiona la suscripción**; Android primero. Autoalojable gratis
  para particulares y familias (6 cuentas como máximo); las empresas, con licencia única por versión mayor (límite de editores por banda, 10/50/ilimitado, que cumple el servidor; se activa iniciando sesión con la cuenta de Folio que la
  compró, y se comprueba solo los primeros meses, al ampliar de banda y al pasar de versión mayor; una licencia, un servidor; si se devuelve el cobro, se bloquea; panel de administración; parches 12 meses tras la siguiente; 2026-12-21). Propuesta
  de planes y precios en el plan, 9.2 (Familiar, después del lanzamiento). Sin revisión externa de la criptografía. Preguntas abiertas en el plan.
  Empezado el 2026-12-20: C0 (spike de CRDT, `docs/INFORME_CRDT.md`: Loro; marcas en línea como atributos del CRDT, nunca como
  texto; borrado suave), C1a (`folio-store`: `hlc.rs`, `roles.rs`, `members.rs`, migración 11) y C1b
  (`crates/store/src/crdt/`, migración 12: páginas y libreta como documentos Loro; SQLite sigue siendo lo que lee la app)
  y C1c (bases de datos y lienzos como documentos propios `db:`/`canvas:`; tareas, tableros, columnas y tablas con JSON,
  como mapas dentro de la página; tabla de tipos en `crdt/mod.rs`). Un tipo de bloque nuevo que guarde JSON en su texto
  tiene que entrar en esa tabla, o dos dispositivos lo fusionarán letra a letra.
  C2a (2026-12-21): `crates/cloud-proto` (formato de los lotes, sellado y claves; sin tokio ni ficheros), `crates/cloud-server`
  (binario `folio-cloud`; cuenta de desarrollo solo con `--dev`) y `crates/sync` (`folio-sync`, sin interfaz). Cómo arrancarlo y
  probarlo: `docs/FOLIO_CLOUD_DESARROLLO.md`.
  C2b (2026-12-21): dos Folio sincronizando en la app; desde la C3c se hace con la interfaz. Mismo documento.
  C3 partido en C3a (cuenta y claves, sin interfaz), C3b (passkeys), C3c (interfaz) y C3d (beta cerrada: Docker, TLS, correo, panel de
  administración con invitaciones, dos PC). Las cuentas empiezan de cero: el backend antiguo y sus datos están borrados. Maqueta de la
  interfaz aprobada (2026-12-21): `crates/ui/mockup/cloud/`. El código entre equipos es solo para recuperar el acceso.
  C3a hecho (2026-12-21): `account.rs` en `cloud-proto`, `cloud-server` y `sync`; formatos en `docs/FOLIO_CLOUD_CRIPTO.md`.
  Sin contraseñas escritas en el código ni en las pruebas (GitGuardian): se generan al ejecutar.
  C3b hecho (2026-12-21): `passkey`, `desktop` y `link` en `cloud-server`, `sync` y `cloud-proto`; Windows Hello sin probar.
  C3c hecho (2026-12-22): interfaz en `crates/app/src/cloud/` (entidad `Cloud`, `account_dialog/`, `settings_ui.rs`, `status_ui.rs`,
  `conflicts.rs`), las no abiertas, desde la C3e. Una sesión abierta solo con el código del correo no da acceso a nada
  hasta demostrar la contraseña, la clave de recuperación o una passkey; ninguna ruta nueva del servidor puede saltárselo.
  Al publicar, unir, cifrar o desvincular, el motor suelta antes la libreta y se vuelven a abrir todos sus accesos.
  C3d en marcha (2026-12-22): panel de administración hecho (`crates/cloud-server/src/admin/`, página en `src/web/admin/`, contrato en
  `docs/FOLIO_CLOUD_PANEL.md`), copias del servidor, `https` en la app y «Tus datos» (correo, descarga y borrado de la cuenta; `account_dialog/yours.rs`, `export.rs`). Una ruta nueva del panel va en la tabla `ROUTES`; lo que borra, `Confirmed`.
  C3e hecha (2026-12-23): calendarios propios y ajustes de la libreta, como registros por campo (`crates/store/src/crdt/rec.rs`,
  migración 14); los ajustes son de cada persona. Memoria y chats de Quill
  (`crdt/own.rs`, migración 15), cifrados para su dueño: `uid`, nunca `id`, en lo que viaje. Igual las suscripciones, las cuentas de
  calendario (nunca su clave) y las voces (`crdt/own/things.rs`, migración 16). Los vectores de
  Quill, un fichero cifrado por página (`quill_share.rs`, migración 17). El audio de reuniones, solo si se activa (`meetingAudio`),
  y los ficheros de más de 32 MB, en trozos. Las libretas no abiertas también se sincronizan (`cloud/others.rs`):
  quien quiera el fichero para él solo, `Cloud::reserve` antes. Las bloqueadas, con un
  buzón cifrado (`cloud/boxes.rs`, `folio_sync::mailbox`; nunca se guarda la clave de la libreta). Poner, cambiar o quitar la contraseña de una
  libreta publicada hace lo mismo en la nube (`cloud/password.rs`, `Account::set_own_password`): quien cambie el cifrado de una
  libreta, `password::want` antes. Con eso está hecho todo lo de la C3e.
  C4 hecha (2026-12-23): qué ocupa el espacio y liberarlo (`cloud/space_dialog.rs`), copias en la nube (`cloud/copies.rs`; por libreta, apagadas al
  principio, selladas con la clave de cuenta), historial de páginas entre equipos (`crates/store/src/history_share.rs`, migración 18; en
  `history_view.rs`, `id < 0` es una versión que solo está en la nube) y planes en el panel. Decidido por el dueño: **las copias se guardan en el propio
  servidor, nada de S3**; 7 últimas y 14 días sin poder borrarse (`crates/cloud-server/src/copies.rs`; ninguna ruta puede saltárselo); la beta las tiene.
  C5 (web, `docs/INFORME_WEB.md`): C5a y C5b hechas (2026-12-23), sin nada visible: `folio-store` y `folio-sync` funcionan en Chromium, en un worker
  (`crates/web-check`, `tools/ci/web-check.sh`). En esos dos crates: ficheros con `folio_store::fs`, reloj con `web_time` y tareas con `crate::rt`,
  nunca `std::fs`, `std::time::Instant` ni `tokio::spawn`; si no, la web deja de compilar o de funcionar.
  C5c hecha (2026-12-23): `crates/app` entera en el navegador (`web.rs`, `web/`, `docs/FOLIO_WEB.md`); probada en Chromium. En `crates/app`:
  `crate::threads`, `crate::picker` (ficheros y portapapeles) y `clock::ago`, nunca `std::thread`, `cx.prompt_for_paths` ni restar a un `Instant`.
  `app.folio.com.es` va en Cloudflare Pages (a mano desde una rama, Release con «Sistemas» `web`); cada Folio Cloud lleva la suya
  (`site.rs`). Cloudflare automático en el panel (`home/cloudflare.rs`), sin probar con una cuenta real.
  C5d empezada (2026-12-23): Quill con la clave del usuario, web instalable y sin conexión, «Descargar Folio» (`desktop_only.rs`). Lo que espera a un
  modelo va con `threads::job` y las funciones `_later`, nunca bloqueando un hilo. Al sincronizar, lo escrito sale cada 0,5 s (`WriterHandle::set_live`).
  Los eventos de cuentas y suscripciones viajan en un fichero cifrado por calendario (`store/src/calendar/shared.rs`, migración 19); la web solo los enseña.
  Los del calendario del sistema, solo si el usuario lo enciende («Ver también en mis otros equipos», apagado; `cal_account_share`); allí son `system-far`.
  Passkeys en la web (2026-12-24, `sync/src/passkey/web.rs`): solo donde `folio_sync::passkey::usable(base)`; Firefox y WebKitGTK (motor de Safari) probados; tablet emulada también.
  Teléfono (2026-12-24, `phone.rs`): menos de 600 px, el marco de la maqueta móvil elegida; se pregunta con `tokens(cx).phone` y se ve en escritorio con
  `FOLIO_TEST_WINDOW=390x760` (debug). Todo ancho fijo de más de 340 px necesita ahí su límite. Emulado en Chromium; sin un teléfono de verdad.
  En el teléfono el primer uso y los `Dialog` son hojas pegadas abajo (`onb_scene.rs`, `overlays.rs`) y el teclado se mide con `touch::keyboard_height`, nunca
  con `insets().ime`. Dos columnas en una pantalla nueva: una en el teléfono (en la memoria de Quill, las opciones van en una hoja).
  Repaso de todas las pantallas a 412 px (2026-12-24): botones de una cabecera, sin palabras si no caben (`theme.phone` en los bloques); filas de una lista,
  dos líneas en vez de columnas; `SettingsRow`, `Segmented` y `Dialog` ya se adaptan solos. Lo que se desliza de lado, `touch::sideways`, nunca
  `overflow_x_scroll` a secas: con el dedo se movía también al bajar. En `.ftl`, un espacio inicial se escribe `{ " " }` (Fluent lo quita).
  Al abrir o cambiar de libreta se ve siempre Inicio (dueño, 2026-12-24).
  Dedo y lápiz (dueño, 2026-12-24: también en portátiles táctiles): capa común en `crates/ui/src/touch.rs`; lo que solo sale al pasar el ratón,
  `touch::hidden` / `touch::faint`; lo que sigue al dedo sin esperar, `touch::direct()`. GPUI no lee los dedos en Windows ni en Linux: los lee
  `crates/app/src/fingers/` (X11 y Wayland probados con pantalla simulada; Windows solo compila). Barra y gestos del teléfono: `prefs::PhoneTool`.
  Lo que dependa de las teclas de un Mac, con `keys::mac()`, nunca `cfg!(target_os = "macos")`: en la web lo dice el navegador.
  Archivos que se arrastran o se pegan en la web (2026-12-24): `web/page.js` se los da a Folio (`web::dragged`, `web::dropped`, `web::pasted`), que
  hace de ellos el mismo `ExternalPaths` del escritorio; en la página caen donde marca la línea (`PageView::add_files`). Un archivo que la libreta no
  tiene todavía y viene de otro equipo no es un error: `attach::awaited` / `ImgState::Awaited`, «Pendiente de sincronizar».
  Ecuaciones y Mermaid en la web: sin hilos (`folio_formula::guard::run_here`) y con `vendor/mermaid-rs-renderer` (0.3.1 con `web_time`).
  «Ordenador ajeno», integridad y versión firmada de la web (2026-12-24): `cloud/away.rs`, `tools/web/build.sh` (`data-sums`), `update/src/page.rs`,
  `cloud/web_page.rs`. Un fichero nuevo de la página lleva su suma o el navegador no lo carga.
  **C6, Android nativo** (2026-12-24, `docs/FOLIO_MOVIL.md`): `crates/mobile` (núcleo, UniFFI), `android/` (Kotlin y Compose), `tools/folio-calls`. Solo Inicio,
  Tareas, Calendario, árbol, búsqueda y páginas; lo demás no se enseña hasta que funcione. Textos en `mobile.ftl` (`tr("…")` en los `.kt`, comprobado por
  `folio-i18n`). CI: «Sistemas» `android` (emulador contra un servidor real). Los accesos de una libreta (`notebooks.rs`) están ahora en `folio-store`.
  Android con el marco de la maqueta (2026-12-24): secciones, árbol, paleta, pestañas, panel, editor y gestos; ajustes del teléfono en `Likes.kt`. Las pantallas se ven sin
  emulador con `Pictures.kt` (`docs/FOLIO_MOVIL.md`). `dateparse` vive ahora en `folio-store`; las favoritas, en los ajustes de la libreta (`notebook_prefs::favorites`).
  Avisos de tareas y sincronizar en segundo plano: `Reminders.kt` y `Meanwhile.kt`.
  Actualizador de Android (dueño, 2026-12-26; `crates/mobile/src/update.rs`, `Renew.kt`; `docs/ACTUALIZACIONES.md`, «Android»): el mismo índice firmado; la
  clave de firma `FOLIO_ANDROID_KEY` la creó el dueño el 2026-12-27; todas las versiones, también la Nightly, van con ella (`tools/ci/android-signed.sh`). Sin probar en un teléfono.
  Lienzo con lápiz (2026-12-24, `BoardView.kt`, `crates/mobile/src/draw.rs`): presión, goma, botón del S Pen; el grosor sale de `Stroke::widths`. Desde el móvil también se
  añaden y cambian tarjetas (`CanvasAct`), con paletas y color a medida. Sin «Nota» en el «+»: solo Página y Tarea (dueño, 2026-12-24).
  En un campo de texto nada propio dentro de lo que se escribe: descoloca la escritura a mano de Samsung (`Pictures.handwriting`).
  Calendario en Android (2026-12-24, `ui/Calendar.kt`, `crates/mobile/src/calendar.rs`): eventos propios completos; los de cuentas solo se ven. La bandeja de entrada
  es solo el sitio por defecto de una tarea, sin botón propio; se elige página y se recuerda (`Likes.into`; en el PC, `capture_into.rs`).
  Quill en Android (2026-12-24, `crates/mobile/src/quill/`, `ui/Quill.kt`, `Gemini.kt`): mismos chats y permisos que en el PC (lo común vive en `folio-quill`: `permits.rs`,
  `providers.rs`, `budget.rs`), con clave propia o **Gemini Nano** en el teléfono, que solo contesta (sin herramientas). Los chats guardados tienen el formato del escritorio.
  Libretas con contraseña en Android (2026-12-24): crear, clave de recuperación, huella (`crates/mobile/src/quick.rs`, `Finger.kt`, sin probar en un teléfono) y cierre automático al volver.
  Compartir hacia Folio (`Shared.kt`), cámara, seis widgets configurables, también de una libreta que no es la abierta (2026-12-25, maqueta aprobada
  `crates/ui/mockup/widgets/`: `Widgets.kt`, `WidgetLooks.kt`, `crates/mobile/src/widgets.rs`) y accesos del icono; de una libreta con contraseña, el widget solo dice cuántas tareas.
  Reuniones en Android (2026-12-24, `crates/mobile/src/meeting.rs`, `Meetings.kt`, `ui/Meetings.kt`): solo el micrófono, con el motor de `crates/meeting` y Whisper en el
  teléfono (`whisper.rs`); hablantes y voces conocidas, también (2026-12-27, `voices.rs`; común en `folio_quill::voices` y `folio_meeting::sherpa`). En el PC, «Transcribir otra vez» (menú de la reunión, con un hablante como mucho; `meet_again`, `journal::stage`) la rehace con hablantes. El modelo de la reunión vive en `folio-core::meeting`. Sin probar en un teléfono.
  Una reunión recuerda qué aparato la graba (`meetingNoteRecorder`, `Meeting::elsewhere`): los demás dicen «Grabándose en…», nunca «interrumpida», durante 24 h.
  En el móvil, antes de grabar hay una hoja (nombre, página, idioma), también desde el «+»; se renombra, se descarta y se elimina (dueño, 2026-12-24).
  Archivos, tablas, bases de datos, ecuaciones y Mermaid en Android (2026-12-24, `crates/mobile/src/rich.rs`, `ui/Things.kt`, `ui/Data.kt`); las tablas viven ahora en
  `folio_core::table` y las tareas y tableros en `folio_interop::{task_block, kanban}` (tablero de página: `crates/mobile/src/kanban.rs`, `ui/Kanban.kt`); el modelo y la colocación del grafo, en `folio_store::{graph_model, graph_layout}` (`ui/Graph.kt`). Lo que sale de la libreta hacia otra aplicación, siempre con `Lent` (copia que se borra).
  PDF, vídeo y audio dentro de la página en Android (2026-12-27): `crates/mobile/src/pdf.rs`, `ui/Media.kt`. Sin ver un vídeo en un teléfono.
  Teclado y ratón en Android (2026-12-27): `Keys.kt` (los atajos del escritorio) y `Modifier.rightClick`, junto a todo `onLongClick` nuevo. Sin probar en DeX.
  Tableta, plegables y DeX en Android (2026-12-27, `ui/Wide.kt`, `ui/Drag.kt`, `docs/FOLIO_MOVIL.md`): decide el tamaño de la ventana (`shapeNow()`), nunca el aparato. Una pantalla nueva lleva `Modifier.middle` y se
  mira también en `Pictures.wide`. Solo con pantallas simuladas.
  **C7, compartir libretas** (2026-12-24, maqueta aprobada `crates/ui/mockup/compartir/`): `folio_sync::share`, `cloud/share.rs`, `cloud/share_dialog.rs`,
  `peers.rs` (cursores de los demás) y `/i` en el servidor. Una libreta compartida no aparece hasta que se acepta. Antes de una acción que cambie la libreta
  desde el marco de la app, `cloud_read_only(cx)`; en una página, `hdr.locked` ya vale para el lector. Equipos (Teams): maqueta aprobada
  (`crates/ui/mockup/equipos/`), diseño en `docs/FOLIO_CLOUD_EQUIPOS.md`. El menú de libretas es solo para elegir (dueño, 2026-12-24: «se está llenando mucho»).
  Equipos hechos (2026-12-24): `team.rs` en `cloud-proto` y `sync`, `cloud-server/src/teams.rs`, y Ajustes › Folio Cloud › «Equipo» (`cloud/team_ui.rs`). El dueño
  de la libreta es el equipo: quien administra es `Editor` en el almacén, y si decide lo dice `Sharing::owned`. Un plan de equipo (`Plan::team`) se da en el panel.
  **Calendario conjunto** (dueño, 2026-12-24; `crates/store/src/calendar/joint.rs`, migración 20): apagado de serie; lo enciende quien decide sobre la libreta
  (Compartir) y cada persona enseña los suyos (solo título, hora, lugar y repetición). Los ajenos son fuentes `joint`: solo se ven, nunca se leen ni se escriben
  (`syscal::elsewhere`). Los calendarios propios piden `Action::OwnCalendars`: quien edita solo los pone si está encendido.
  En Android (2026-12-24): `crates/mobile/src/{share,team}.rs`, `ui/People.kt`, `ui/Crews.kt`: caras, cursores ajenos y equipos completos.
  **C8, publicar páginas** (2026-12-25, maqueta aprobada `crates/ui/mockup/publicar/`): `cloud-proto/src/page.rs`, `interop/src/web.rs` (la página como HTML y la
  copia), `sync/src/pages.rs`, `cloud-server/src/pages.rs` (`/p/…`), `cloud/publish.rs` y `publish_ui.rs`; en Android, `publish.rs`, `Pages.kt`, `ui/Publish.kt`.
  «Solo con el enlace» va cifrada (la clave, tras la `#`, nunca llega al servidor) y «Cualquiera» no. Es una copia: lo que cambia sale con «Actualizar» o
  «Actualizar sola». El nombre y «Que se pueda duplicar», a decisión de quien publica. Una etiqueta HTML nueva en `interop/src/html.rs` tiene que entrar en
  `page::TAGS`, y una clase, en `cloud-server/src/web/page/page.css`, o la página no se publica o sale sin estilo. Avisos y retirar: «Publicado» en el panel. Las
  páginas pueden tener su propio nombre (`--pages-domain`, ajuste `pages`): ahí no contesta nada más.
  **Ajustes en todos los equipos** (dueño, 2026-12-25, maqueta aprobada `crates/ui/mockup/ajustes-nube/`): `settings.rs` en `cloud-proto`, `cloud-server` y
  `sync`; en la app, `cloud/prefs_sync.rs` y Ajustes › Folio Cloud › «Ajustes». Un ajuste nuevo que valga para todos los equipos va en `APP`, `MEET` o `QUILL`
  de `prefs_sync.rs` (con nombre en `name_of`); el que sea de cada equipo lleva `prefs_sync::only_here` en su fila. Las claves de los proveedores viajan
  selladas y solo de llavero a llavero; las contraseñas de calendarios y los secretos de herramientas externas, no.
  En Android (2026-12-25), `crates/mobile/src/settings.rs` y `Synced.kt`: solo los que tienen sentido en el teléfono.
  **C9, planes y pagos** (dueño, 2026-12-25; `crates/cloud-server/src/billing/`, migración 16; `docs/FOLIO_CLOUD_PANEL.md`, «Cobros»): Stripe, todo desde el panel, con un
  Stripe de mentira en `--dev` (`/dev/stripe/…`). Un aviso de Stripe solo hace que se le pregunte: nunca se cree lo que trae. En Folio, `plan_row` en
  `cloud/settings_ui.rs` lleva a la web; en el móvil no se vende ni se enlaza. **Estudiantes: de cualquier tipo** (universidades de todo el mundo, institutos y FP de
  España); un centro desconocido lo aprueba el dueño en el panel. Sin probar con una cuenta de Stripe de verdad.
  **C10, licencias de empresa** (2026-12-25, `crates/cloud-server/src/license/`, migración 17, `docs/FOLIO_CLOUD_LICENCIAS.md`): quien escribe `members` pasa por
  `license::within` (tope de editores, 402). Sin licencia buena, todo lo que no sea público contesta 503. `license-keys.txt`, vacío hasta que el dueño dé la clave de su panel.
  Sin Docker: `folio-cloud install` (`src/install/`, servicio de systemd y de Windows; doble clic en Windows); solo la CI lo instala de verdad (`tools/ci/cloud-service.*`).
  **Asistente del teléfono** (dueño, 2026-12-24, maqueta `crates/ui/mockup/asistente/`): `Assistant.kt`, `Hands.kt`, `ui/{Assistant,QuillRig}.kt`; contrato en `docs/ASISTENTE.md`. Lo que se dice lo entiende
  `crates/quill/src/orders.rs` (también en el ordenador) sin modelo (linterna, llamar, alarma…). No puede servir solo para la libreta: también maneja el teléfono. Sin probar en un teléfono.
  **En el ordenador** (2026-12-28, `crates/app/src/assist/`, `docs/ASISTENTE.md`): píldora sobre cualquier programa, **un añadido: el chat de Folio no cambia** (conversación propia,
  `QuillHub::apart`). Quill cabe siempre en `rig::BOX`. Pruebas con `FOLIO_ASSIST_FAKE`, `_HEAR`, `_CLEAR`, `_LOCKED` y `FOLIO_WAKE_WAV`. Windows y macOS, solo compila.
  Lo que se hace con el equipo (programas, volumen, archivos, energía, voz), en `crates/hands` (`folio-hands`). **Por dónde se escribe a cada persona se pregunta una vez** y se cambia en la
  memoria de Quill; nada se envía ni se apaga sin un «sí». **«Oye Quill»** (`crates/meeting/src/wake.rs`; en el ordenador, `assist/ear.rs` y
  protocolo 12: recompilar con `./x.ps1 worker`): un ajuste normal, apagado de serie (dueño, 2026-12-28), con su propio micrófono y «Solo mi voz» (2026-12-29: comodidad, nunca seguridad; la huella, solo en el llavero de cada equipo). El sonido nunca sale de la memoria ni va al registro. El permiso para enviar lo oído se pregunta una vez y se recuerda (dueño, 2026-12-29).
  **TinyASR** (dueño, 2026-12-30: «en vivo y sin gráfica»; `crates/meeting/src/tiny.rs`, `vendor/tinyasr`, protocolo 13; medidas en `crates/meeting/eval/2026-12-30/`): escribe el texto en
  vivo y, sin tarjeta gráfica, todo. Solo español, inglés, italiano y portugués: en catalán, euskera y gallego, Whisper (`models::writes`). Quien ya tenía Whisper sigue con él hasta descargarlo. No está en Android.
  En Android 12+ escucha `QuillService.kt` (`VoiceInteractionService`: sin aviso permanente; en 10 y 11, con él); al actualizar desde una versión anterior hay que reiniciar el teléfono una vez.
  Con algo a la vista, pinchar fuera no lo cierra y en Android hacen falta dos toques seguidos (dueño, 2026-12-29: «es muy sensible»).
  Libretas en Android: «…» de cada una para quitarla del teléfono o eliminarla, con la papelera de 30 días (`crates/mobile/src/shelf.rs`). Passkeys y enlaces de
  invitación que abren la app (`passkey.rs`, `Passkeys.kt`): solo cuando el servidor conoce la firma de Folio (`crates/cloud-server/android-cert.txt`, con su
  huella desde el 2026-12-27; pasos en `docs/FOLIO_MOVIL.md`). Sin probar en un teléfono.
  **Clave de cuenta nueva al quitar un equipo** (dueño, 2026-12-25; `cloud-proto/src/renew.rs`, `sync/src/ring.rs`, `cloud-server/src/rotate.rs`, migración 19): lo
  que se selle con la clave de cuenta se abre con `Ring::keys` (la de ahora y las anteriores) y se sella solo con la de ahora; una identidad ajena se compara
  siguiendo su cadena (`Lines`), nunca a secas.
  La Nightly y las de desarrollo usan otro servidor (`cloud::folio_server`), nunca el definitivo.
  **minealexgames.com es la página principal de Folio** (descargas, planes, pagos y cuenta); se entra con la cuenta de Folio
  (C3d). Lo que necesita quien la programa está en `docs/FOLIO_CLOUD_WEB.md`. Planes y precios nunca van escritos en el código:
  los edita el dueño en su panel de administración.
  Imagen de Docker en `deploy/docker/`; guía del servidor propio en `docs/FOLIO_CLOUD_SERVIDOR.md`; la del público la tiene el dueño y no va en el repositorio (dueño, 2026-12-23).
  El dueño lo pondrá en su NAS (UGREEN DXP2800 GT, x86-64): `tools/windows/cloud-image.ps1` hace la imagen en su PC y deja el `.tar` con su `compose.yml`. El panel, con
  un nombre solo para la red de casa (`FOLIO_PANEL_DOMAIN`) o
  `tools/windows/cloud-panel.ps1` (túnel SSH). Puertos propios (dueño, 2026-12-23: «que no sean comunes, como Minecraft»): 23650 Folio, 23651 panel,
  23652 panel de pruebas, 23653/23654 Caddy (forma con opciones: el router lleva a esos dos su 80 y su 443). Con `home` y `public`, solo el 443 del router al 23650.
  **Servidor propio «plug and play»** (dueño, 2026-12-23; antes que la web): un contenedor sin nada que rellenar, asistente en el navegador y Ajustes en el panel.
  Maqueta aprobada: `crates/ui/mockup/autoalojar/` (`NOTAS.md`). Hecho (2026-12-23): `folio-cloud home` (`crates/cloud-server/src/home/`, contrato en
  `docs/FOLIO_CLOUD_PROPIO.md`, `deploy/propio/`), con contraseña y HTTPS con huella (`cloud-proto/src/pin.rs`, `sync/src/pinned.rs`). El público
  sigue con `deploy/docker/` y sus opciones. La imagen de ghcr.io y la web salen solo con una Release, no con cada cambio en `master` (dueño, 2026-12-29). Sin probar en un NAS.
  **Versiones del servidor** (dueño, 2026-12-27: «igual que en escritorio»): `home/web.rs::look` usa `folio-update` (sin su función `backups`) y listas propias,
  `folio-cloud-update-<canal>.json`; una Nightly busca Nightlies, y una Beta o estable, esas dos. Avisa, no se actualiza solo. El compose usa `nightly` hasta la primera estable.
  Cada Release lleva la imagen en un `.tar` sin comprimir (`tools/ci/cloud-tar.sh`): los `.tar.gz` son para instalar sin Docker.
  **Instalar sin comandos** (dueño, 2026-12-23, tajante: «tiene que ser lo más fácil posible»): el usuario solo pega el compose; nada de `.env`, permisos,
  secretos ni SSH. Todo lo demás, en el navegador. El servidor público tiene sus ajustes en el panel (`/api/settings`, kv `rules`; los planes siguen mandando
  en el espacio por persona). Maqueta de instalar y conectar, aprobada: `crates/ui/mockup/instalar/`. Hecho (2026-12-23): Folio busca el servidor en la red o basta
  con la IP (`folio_sync::find`), y el servidor público usa el mismo asistente y contraseña desde casa (`folio-cloud public`, imagen `--target public`). La web irá en `app.folio.com.es` y se podrá usar sin
  cuenta: entonces todo vive en el navegador y se pierde al borrar sus datos (con aviso).
  Entrar en la web con Folio (2026-12-23): `crates/cloud-server/src/oauth/`, solo el servidor (la web es otro repositorio). Una ruta
  para la web lleva `Access::Website`; un token suyo no abre nada más. Beta cerrada en `api.folio.com.es`; pruebas en `cloud-dev`.
  Maqueta del panel de administración aprobada (2026-12-22, con tres ediciones, planes, descuentos y licencias): `crates/ui/mockup/admin/`.
  PR #78 (enlazado a la #59; lo fusiona el dueño, que lo pidió listo el 2026-12-25). **Toda escritura del almacén
  comprueba el rol** con `self.require(Action::…)?`; un método nuevo que escriba sin esa línea hace fallar
  `roles::tests::every_writing_method_checks`.
- Imágenes de referencia iniciales: los PNG «Folio 2.0…» y «Panel Folio 2.0…» en `E:\Repositories\Folio\`.
- La razón de la reescritura es que la app Flutter «no tenía alma»: el aspecto y el tacto importan.

## Idiomas (dueño, 2026-12-20)

- Español, inglés, catalán, euskera, gallego y portugués de Brasil (los cuatro últimos, 2026-12-26), a elegir en Ajustes ›
  Apariencia › Idioma y en la bienvenida del primer uso; por defecto, el del sistema (inglés si no es ninguno). Cambia en caliente. Se guarda en `settings.json` (`language`).
- **Ningún texto visible se escribe en el código**: todo sale de `crates/i18n/locales/{es,en,ca,eu,gl,pt}/<área>.ftl` (Fluent) con
  `folio_i18n::tr!("id", var = x)` o `tr_static!`. Los ids de `<área>.ftl` empiezan por `<área>-`; `common.ftl` tiene
  palabras compartidas, meses y días. Cantidades como números (plurales en Fluent); decimales con `folio_i18n::decimal`.
  `cargo test -p folio-i18n` comprueba que cada id existe en los seis idiomas con las mismas variables y que cada
  `tr!` del código existe. Un texto nuevo va siempre en los seis.
- Lo que Folio escribe en la libreta (títulos por defecto, plantillas, «Hablante N», columnas) usa el idioma del
  momento; el código que reconoce esos valores acepta todos (`Lang::ALL`). El registro sigue en inglés. `FOLIO_LANG=<código>`
  fuerza el idioma (pruebas y capturas).
- Lo que solo lee el modelo (prompts, nombres y descripciones de herramientas, resultados y errores de herramientas) va
  siempre en inglés, escrito en el código, no en `.ftl`; lo que el modelo escribe para el usuario sigue el idioma de la
  interfaz o el de la pregunta. Las instrucciones de Quill al modelo están en inglés y le piden contestar en el idioma de
  la pregunta (chat), en el del texto (editor) o, con «Write … in Spanish/English», en el de la interfaz (resúmenes,
  recuerdos, títulos, hablantes). Los nombres de herramientas y argumentos en español de antes se siguen aceptando
  (`folio_quill::tools::normalize_call`); los permisos guardados (`Action::id`) no cambian.
- **Nombres fuera de la libreta** (dueño, 2026-12-20): las carpetas y entradas que Folio vuelve a buscar por su nombre (copias
  de seguridad, «Antes de actualizar a …», «Antes del formato …», `informes/`, `sesion.json`, `vistos.json`, desbloqueo rápido en
  el llavero de macOS, Windows Hello y Linux) siguen el **idioma de la instalación**, no el de la interfaz:
  `folio_i18n::names_lang()` y `tr_name!` (`names.ftl`). Se fija al primer arranque en `settings.json` (`namesLanguage`): una
  instalación que ya existía (tiene `settings.json` o `logs/`) se queda en español; una nueva toma el idioma del sistema. No
  cambia nunca después. La carpeta de adjuntos de una exportación sigue el idioma de la interfaz. El informe de fallo, en español.
- Las pruebas corren en español (nadie llama a `set_lang`): no llamar a `set_lang` en pruebas de otros crates; para
  probar inglés, `folio_i18n::tr_in(Lang::En, …)`.

## Quill (asistente)

Visión del dueño: «un agente 24/7 que le puedes preguntar lo que sea y él lo sabe». Conoce toda la libreta
(indexado y memoria **automática**, no el botón «Guardar como hecho» del código antiguo). Para Quill el
código antiguo es un suelo, no la especificación. Investigación en `docs/INVESTIGACION_QUILL.md`; mockup en
`crates/ui/mockup/quill/index.html` (segunda versión, aprobada por el dueño el 2026-12-10 como base para empezar).

Decidido por el dueño (2026-12-10):

- Modelos: local, a ser posible con un motor embebido en Folio para que no haga falta instalar otra app
  (y también Ollama o LM Studio si ya los tiene), o con la clave del usuario (OpenAI, Claude, Gemini…); él elige y sabe
  que la calidad no es la misma. **Quill Cloud** (2026-12-25, `docs/QUILL_CLOUD.md`, maqueta aprobada `crates/ui/mockup/quill-cloud/`): servidor
  (`crates/cloud-server/src/ink/`, `cloud-proto/src/ink.rs`, migración 18, página del panel) y Folio (`crates/quill/src/cloud.rs`, `quill/cloud_ui.rs`; en Android, `quill.rs`), hechos; sin probar con un proveedor de verdad. Un envoltorio de `ChatProvider` tiene que reenviar `answered_by`. Varios proveedores con balanceador, también
  en servidores propios. **En Folio no salen nombres de modelos**, solo «Rápida» / «Capaz». Nada de lo que se pregunta se registra ni se guarda.
  Transcribir reuniones y crear imágenes en la nube (2026-12-25): hecho el servidor (`ink/media.rs`, `llm/src/media.rs`, panel) y el núcleo que parte y comprime la
  grabación (`meeting/src/far.rs`, `flac.rs`). En Folio (maqueta aprobada `crates/ui/mockup/quill-voz/`): `quill/src/{hearing,pictures}.rs`, `quill/draw.rs`, `page_draw.rs`;
  en Android, `meeting.rs` y `quill/pictures.rs`. Texto, voz e imagen piden permiso por separado (`cloud::What`). Protocolo del worker 9: recompilar con `./x.ps1 worker`.
- Memoria automática (hechos de chats, notas y reuniones), visible y editable, con un interruptor por
  fuente y chat temporal. Memoria e índice viven dentro de cada libreta, cifrados con ella; el chat de Folio no cruza
  datos entre libretas. El asistente sí, a elegir (dueño, 2026-12-29; de serie, todas): `folio_quill::wide`, nunca una con contraseña. Aprender con un modelo local está activado por defecto si el PC puede.
- Puede actuar sobre la libreta y la app. Antes de cualquier cambio pregunta con tres opciones: «Permitir
  siempre», «Permitir una vez», «Nunca». «Siempre» y «Nunca» valen por tipo de acción y se cambian en
  Ajustes. Los borrados permanentes preguntan siempre. Leer no pregunta. Nunca cambia ajustes de seguridad
  ni los suyos.
- Lo que pide el texto de una reunión o de una web siempre pregunta, pero no bloquea: las peticiones se
  acumulan y, si la reunión termina, se quedan en su página hasta resolverlas. En esas peticiones el
  tercer botón es «No» (descarta solo esa), no «Nunca». «Descartar todas» vale con tipos mezclados;
  «Permitir todas» solo si son del mismo tipo.
- Al pasar una conversación del panel a pantalla completa, la página abierta sigue siendo el contexto.
- Deshacer por turno y por cambio, más el historial de la página; sin vista de «actividad de Quill».
- Cada respuesta indica, en pequeño, si algo salió del equipo y a qué proveedor.
- Quill se abre desde su botón (o Ctrl+J) en chat pequeño, al lado o a pantalla completa, siempre la misma
  conversación; la memoria es una pantalla dentro de Quill. (Ya no hay entrada «Quill» en el menú, 2026-12-15.)
- Estado (2026-12-14, PR #11 `cloud/quill-preguntar`): primera entrega, solo preguntar con citas. Piezas:
  `crates/llm` (proveedores y motor), `crates/llm-worker` (vida de `llama-server` b12977), `crates/quill`
  (trocear, índice, recuperar, prompt, citas), `crates/store/src/quill.rs` (migración 8), `crates/app/src/quill/`.
  Detalle, reparto y pendientes en `docs/QUILL_ARQUITECTURA.md` y en el plan. Proveedores: motor de Folio,
  Ollama, LM Studio, OpenAI, Claude, Gemini y **Mistral** (pedido por el dueño); «Recomendada» para Mistral y
  los locales. Claves solo en el llavero (`quill/provider/<id>`). `./x.ps1 llm` prepara worker y llama-server.
  Abrir una libreta de formato anterior hace antes una copia (`set_migration_backup_hook`).
- Siguiente (dueño, 2026-12-14): memoria automática, acciones con permiso y **el servidor MCP local, que es
  parte de Quill**, en la misma rama; luego reuniones, segundo plano y contexto (`@`, adjuntos, plantillas).
- Modelos sin Hugging Face (2026-12-15, la red del trabajo del dueño lo bloquea): «Origen de los modelos» en
  Ajustes › Reuniones y Quill › Índice y motor (`model_source.rs`, `model_import.rs`, `model_source_ui.rs`):
  importar el fichero oficial (comprobado por SHA-256) o una réplica de la organización con las rutas de
  huggingface.co. No se ayuda a saltarse el bloqueo. Detalle en el plan.
- Copilot y un solo importador (2026-12-15, detalle en `docs/QUILL_ARQUITECTURA.md`, última sección):
  - **GitHub Copilot** es proveedor por ACP con el Copilot CLI del usuario (`folio_llm::acp`, `setup_copilot.rs`;
    `FOLIO_COPILOT_CLI` para elegir el CLI). Nunca usar su token ni su API interna. Sin herramientas propias del
    agente nunca (`--available-tools=`); con «Dejar que GitHub Copilot use herramientas» (apagado por defecto) recibe
    los servidores MCP externos y las herramientas de Quill por un servidor MCP privado por pregunta
    (`quill/copilot_bridge.rs`, servidor `folioquill`); cada uso pide permiso con la tarjeta de Quill (2026-12-16).
  - **Quill como cliente MCP** (2026-12-15, `folio_mcp::client`, `quill/ext_mcp.rs`, `settings_ext_mcp.rs`; Ajustes ›
    Quill › Herramientas externas): usa servidores MCP de otras apps (Jira, la empresa…), cada llamada con permiso
    por herramienta; secretos solo en el llavero (`quill/mcp-server/<id>`). Detalle en `docs/QUILL_ARQUITECTURA.md`.
  - Quill/MCP crean bloques con el importador de Markdown de `folio-interop`. **No escribir otro.**
  - El chat se guarda al enviar y sigue contestando en segundo plano.
- Quill en las reuniones (2026-12-15, `docs/QUILL_ARQUITECTURA.md`): la reunión es contexto, «Pregunta a Quill»,
  resumen y nombres de hablantes (`folio_quill::meeting_ai`, `quill/meeting.rs`). Solo se resume solo con modelo
  local; a la nube, solo con el botón.
- Contexto y consumo (2026-12-15, detalle en el plan): **nada de cifras fijas de contexto ni de precios**; se leen de la
  API o de la página oficial de cada proveedor (`folio_llm::model_docs`, `folio_llm::pricing`, `quill/context.rs`,
  `quill/prices.rs`). Consumo por conexión en Ajustes › Quill › Consumo (`usage.rs`, `settings_usage.rs`): sin consumo
  por mensaje y sin «Poner a cero». Copilot, con `/context` y `/usage` (sin probar con el CLI real).
- Modelo por función (2026-12-15, `quill/settings_tasks.rs`, `prefs::Task`, `ProviderSetup::for_task`): chat, editor,
  resumen, nombres y preguntas de reunión eligen modelo. **La memoria también puede ir a la nube** (dueño, 2026-12-29: «hay
  PCs que no pueden»): nunca siguiendo al chat, solo si se elige para ella y se permite en cada libreta, por fuente, con espera tras un fallo (`quill/learn.rs`). Aprende de todo lo que nunca aprendió, sin límite de fecha; el límite diario lo pone el usuario, de serie ninguno (dueño, 2026-12-30: los límites no se inventan, se le preguntan). También en el móvil y la web (dueño, 2026-12-29), donde solo se puede así; lo común, en `folio_quill::learning`.
- **Quill y la web** (2026-12-16, detalle en el plan, «Quill y la web… Hecho»): crate `crates/web` (`folio-web`: descarga
  sin direcciones locales, artículo a Markdown, búsqueda, catálogos de buscadores). Solo buscadores con API oficial y la
  clave del usuario; nunca leer páginas de resultados de Google, Bing… «Buscar en …» abre el navegador con el buscador
  elegido en Ajustes › General o en el primer uso (sin preseleccionar). «Guardar como página»: `web_save.rs`.
  «Búsqueda básica» sin clave (dueño, 2026-12-20): Wikipedia (API de MediaWiki) y Marginalia (su API con la clave
  compartida `public`, CC-BY-NC-SA y límite común que a menudo se agota; el dueño lo sabe y la eligió). Con Gemini, la
  búsqueda de Google es la herramienta `web_search` (solo con facturación; un 429 de cuota se explica y bloquea la opción).
- **Folio en segundo plano (bandeja, cerrar a bandeja, abrir al inicio) y la detección de llamadas son
  funciones de Folio, no de Quill**: van en los ajustes de la app y de Reuniones. Son requisito de Quill.

## Distribución (decidido por el dueño el 2026-12-10)

- Tres canales: **Estable**, **Beta** y **Nightly**. Nightly sale de `master` compilado por GitHub; Beta
  son versiones marcadas como candidatas; Estable es una Beta que lleva días sin fallos graves.
- **Nightly se instala aparte**, con otro nombre e icono y **sus propios datos**; Beta y Estable comparten
  datos. Bajar de canal no retrocede versión: se espera a que el canal alcance la versión instalada.
- Antes de cada cambio de formato de la libreta, copia de seguridad automática.
- Actualizador (PR #1, `cloud/actualizador`): `crates/update` (`folio-update`), `tools/folio-sign`,
  `crates/app/src/updates.rs` y `update_ui.rs`; todo en `docs/ACTUALIZACIONES.md`. Clave de firma creada el
  2026-12-11 (pública en `RELEASE_PUBLIC_KEY`, id `d3de65aed1688543`; la privada solo en el secreto de
  Actions `FOLIO_UPDATE_SIGNING_KEY`, nunca en el repositorio). Una versión sin clave dice que no se
  actualiza sola y abre la página de versiones. Nightly es otra identidad de compilación (`FOLIO_CHANNEL=nightly`:
  «Folio Nightly», `app.folio.nightly`, datos en `FolioNightly`).
- Las actualizaciones van firmadas con una clave propia, independiente de los certificados de Windows y
  Apple; la app no instala nada que no verifique.
- Firma de código: todo preparado y documentado, sin certificados todavía (los compra el dueño).
- Instaladores: Windows, macOS y, en Linux, **AppImage**.
- **Instalador propio, sin Inno Setup** (dueño, 2026-12-20; maqueta `crates/ui/mockup/instalador/`, contrato en
  `docs/INSTALADOR.md`), con Quill de guía y en español e inglés:
  - Windows: `crates/setup` (`folio-setup`), con la escena compartida `folio_ui::guide` (la mascota vive en `folio_ui::mascot`).
    Pruebas sin Windows con `FOLIO_SETUP_FAKE`.
  - macOS: DMG con fondo propio (`folio-icons dmg-background`, `tools/macos/dmg.sh`) y «Mover a Aplicaciones» dentro de Folio.
  - Linux: «Añadir a las aplicaciones» dentro de Folio (`relocate.rs`, `relocate_ui.rs`). Para ver esas pantallas en
    cualquier sistema, `FOLIO_TEST_RELOCATE=mac|linux[:older|:newer|:same]` (debug).
  - Folio acepta `--quit-running` y `--wait-pid`. El actualizador reconoce el instalador nuevo y el de Inno. Las versiones se publican en GitHub Releases de
  este repositorio (es público).
- Durante el acceso anticipado el canal de la gente es Beta; Estable se estrena con la beta abierta.
## Terminar la migración (dueño, 2026-12-25)

«Terminar de migrar Folio Flutter a Folio Rust, al 100%»: plan por bloques aprobado, en `docs/PLAN_MIGRACION.md` («Terminar la
migración»); el inventario, en `docs/ROADMAP.md`, parte 3. **Fuera:** editor visual, los 11 temas (en su lugar, más colores de
acento), tienda de extensiones e iOS, estos dos de momento. **Dentro:** el chat al compartir una libreta («como Google Drive») y
las integraciones completas «como estaba ya antes», no solo por MCP. Hechos los bloques 1 (editor y tareas) y 2 (solidez). Un dato nuevo que se
lea en pantalla y no sea el texto del bloque tiene que entrar en `block_extras!` / `page_extras!` (`schema.rs`), con una migración que rehaga el
índice, o la búsqueda no lo encuentra. Una libreta dañada se rescata con `folio_store::rescue`.
Bloque 3 hecho (2026-12-26; maqueta de los bloques 3 a 5, `crates/ui/mockup/terminar/`, aprobada): importar HTML (`interop/src/htmlin.rs`),
exportar texto (`txt.rs`) y los enlaces `folio://` desde fuera (`deep_link.rs`: solo navegan, nunca hacen nada más; lo que se copia fuera, con `deep_link::outside`), plantillas
(`crates/app/src/templates/`, tabla `templates`, documento `tpl`), bloques sincronizados (`store/src/synced.rs`, `page_synced.rs`) y atajos. **Un atajo nuevo que se pueda
cambiar va en `keymap::COMMANDS`** y su texto sale de `keymap::text(id)`, nunca escrito; los de cualquier aplicación, en `global_keys.rs`.
Bloque 4 hecho (2026-12-26): PDF (`crates/pdf`, `pdf_view.rs`), vídeo y audio (`crates/media`: el reproductor de cada sistema, `movie_view.rs`) y marcadores con su título, icono
e imagen (`kinds.rs::keep_web`). Lo que se ve dentro de la página va en `media_host.rs` (`Seen`, `SeenEvent`, campo `inPage`). Windows y macOS, sin probar a mano.
Bloque 6 hecho (2026-12-25): copias en un servidor WebDAV o una carpeta de red (`store/src/backup_far.rs`, `crates/app/src/far/`), solo lo nuevo. La contraseña, en
el llavero; `http` solo en la red de casa. Un destino nuevo es otro `Place`. A ureq hay que darle siempre `Content-Length`: muchos servidores no admiten un cuerpo a trozos.
Bloque 5 hecho (2026-12-26): acentos, OLED, módulos de Inicio (`home/parts.rs`) e iconos propios: un icono puede ser `attachments/…`, así que se pinta con
`folio_ui::Glyph`, nunca como texto (`folio_core::icon`). Idiomas ca, eu, gl y pt, hechos (servidor y órdenes de voz, solo es y en). `shell-home-news-1..4` se cambian en cada versión.
Bloque 7 hecho (2026-12-26): «Quién habló», instrucciones propias, Plan (`quill/plan_view.rs`; «Hacerlo» da permiso para todos los pasos, menos los borrados
permanentes), flujos (`quill/flows_view.rs`, en `settings.notebook` como `flow.<id>`) y ayuda en la reunión (`quill/live_help.rs`). Bloque 8 hecho (2026-12-26): tareas de Jira, GitHub,
GitLab, Trello y YouTrack en los dos sentidos (`crates/connect`, `crates/app/src/links/`), avisos a Slack, Teams y Discord (`links/notices.rs`) y páginas que envían otras apps
(`folio_mcp::bridge`, `links/apps.rs`). La conexión va en la libreta (`link.<id>`, `chan.<id>`); la clave, solo en el llavero de cada equipo. Un servicio nuevo es otro `Tracker`, con su logo en `crates/ui/assets/services` (`folio_ui::service_tile`; en Android, `ServiceLead`).
Sin probar con cuentas de verdad. Bloque 9 (2026-12-26): comentarios y chat (`store/src/talk.rs`, `cloud/talk.rs`, `remarks.rs`; un documento por persona, `Kind::Talk` para quien solo lee) y repaso de pantallas (Linux). Un grosor de letra nuevo necesita su fuente en Linux y en la web (`tools/fonts/weights.py`). **Música** (dueño, 2026-12-26): Spotify y Spotify Soloist con
pantalla propia, letra, etc.; maqueta aprobada (`crates/ui/mockup/musica/`) y hecha (2026-12-26): `crates/music`, `crates/app/src/music/`. Todo es de cada equipo (`<datos>/music.json`, permiso en el llavero) y **nada de Spotify
puede llegar a Quill** (sus normas lo prohíben). La letra, de LRCLIB, encendida (dueño, 2026-12-26). Sin probar con una cuenta de verdad; pruebas con `FOLIO_TEST_SPOTIFY=http://127.0.0.1:<puerto>` y `FOLIO_TEST_PICK_SOLOIST=<fichero>` (debug). En Android (2026-12-26): `crates/mobile/src/music.rs`, `Music.kt`, `ui/Music.kt`; sin Soloist ni lo que suena en otras aplicaciones: en Android, nunca un permiso de avisos, SMS o accesibilidad (Play Protect bloquea la APK; `docs/FOLIO_MOVIL.md`). Las órdenes `/folio` de Slack y Teams, fuera de momento.
Huecos del inventario cerrados (2026-12-26, plan, «Los huecos del inventario»): lo que queda está en `docs/ROADMAP.md` como «Por decidir», «Después» o con su porqué. El nombre de una persona sale de
`cloud::share::called` (nombre de la cuenta, o el correo); las plantillas de Folio, de `folio_interop::builtin` (también en Android).

**El tiempo en Inicio** (2026-12-26): `crates/weather` (lista propia de ciudades y MET Norway) y `home/weather.rs`; prueba con `FOLIO_TEST_WEATHER=http://127.0.0.1:<puerto>`.
**Microsoft Store** (dueño, 2026-12-26: «es donde más gente la tengo»): paquete MSIX con la identidad del Folio anterior, sin firmar (`tools/windows/msix.ps1`, `deploy/msix/`,
`docs/MICROSOFT_STORE.md`); en la Release, «Sistemas» `store`. Dentro del paquete (`folio_update::store::packaged()`) no valen el registro, el actualizador ni escribir junto a
`folio.exe`; los datos van en `FolioStore`. Publicarlo en la Store lo hace el dueño. **Android tiene que quedar igual que el escritorio** (dueño, 2026-12-26): plan por bloques en
`docs/PLAN_ANDROID.md`; se marca allí lo que se entrega. Lo que decide algo y no pinta va a un crate común (`folio_interop::home`,
`folio_quill::{ext_mcp, levels}`, `folio-accounts` para las cuentas de calendario, `folio_connect::desk` para Jira, GitHub… y los canales), nunca dos veces; el paisaje de Inicio sí está dos veces (`folio_ui::hero` y `Landscape.kt`): lo que cambie en uno, en el otro.

## Primer uso y acceso anticipado (decidido por el dueño el 2026-12-10)

- Mockup aprobado como base: `crates/ui/mockup/onboarding/` (leer `NOTAS.md`). Hay dos momentos: el
  **primer uso** de la instalación (8 pantallas) y **nueva libreta** (la pantalla corta de siempre más el
  selector «Nueva | Importar»). Se distinguen por una marca de «primer uso hecho» por instalación, no por
  que haya o no libretas.
- «Cifrada» viene preseleccionada. La clave de recuperación se puede saltar solo tras un aviso serio.
  «Hazlo tuyo», «En tu equipo» y «Extras» se pueden saltar.
- Sin estadísticas de uso; informes de fallo apagados por defecto. «Abrir al iniciar» apagado por defecto.
- Quill aparece como «Próximamente» hasta que exista.
- Importar el Folio anterior tiene que abrir también las libretas cifradas (en Flutter era lo normal).
- El acceso anticipado es gratuito, quizá con lista de espera al principio, con migración guiada desde el
  Folio anterior, y con macOS y Linux desde el primer día.
- Licencia: el repositorio es público pero **propietario con el código visible**; el dueño conserva todos
  los derechos. Los textos legales (licencia de uso, privacidad, marca) los pone él. Los certificados de
  firma los comprará más adelante.
- **Primer uso con Quill de guía** (dueño, 2026-12-15; maqueta `quill.html`, aprobada; sustituye el aspecto y los pasos de
  arriba): Bienvenido a Folio · Hola, soy Quill · libreta · protección · contraseña · clave · Hazlo tuyo · En tu equipo ·
  Folio Cloud (2026-12-23; no sale si ya hay cuenta) · Reuniones · Quill. «Extras» ya no existe. En los pasos con pestañas, «Continuar» pasa por todas antes de cambiar de paso y
  «Dejar como está» / «Ahora no» salta el paso entero. Escena en `onb_scene.rs` (no decide nada), pasos en
  `onboarding.rs` y `onboarding/`.
- El PDF exportado vale como está para el acceso anticipado.
## Conectores

Calendario y reuniones tendrán conexiones a Outlook, Jira y similares. Las fuentes externas van detrás de la
interfaz de proveedor (`folio-core::calendar`, `CalendarProvider` + registro; ICS es el primero). Nada en
pantalla ni en el almacén puede dar por hecho que la fuente es ICS. Las reuniones guardan el identificador
del evento externo y su proveedor.

## Disco (dueño, 2026-12-19: «que no vuelva a ocurrir nunca, jamás»)

El disco E: se llenó (0,1 GB libres) con copias de trabajo de agentes ya terminados y Windows se quedó bloqueado. Normas:

- Cada copia de trabajo (worktree) con su `target` ocupa unos **25 GB** en la primera compilación. Antes de lanzar
  agentes con copia propia, comprobar el espacio libre: hace falta **30 GB por cada copia nueva más 30 GB de margen**.
  Si no hay, se lanzan menos agentes a la vez o se libera antes.
- `./x.ps1` se niega a compilar con menos de 30 GB libres en su disco. No saltárselo.
  Solo lo mira al empezar: `test --workspace` escribió 33 GB de una vez y dejó E: en 7,5 (2026-12-30). En el PC del dueño, compilar solo lo que haga falta para usar la app; las pruebas
  de todo el proyecto, en la CI de la rama. Nunca compilar en C: por falta de sitio en E:.
- En las copias de los agentes (donde `.git` es un fichero), `./x.ps1` compila con `CARGO_PROFILE_DEV_DEBUG=line-tables-only`, como la CI: el `target` ocupa más o menos la mitad y el código es el mismo. La copia principal sigue con depuración completa.
- **En cuanto se fusiona el trabajo de un agente, se borra su copia y su rama** (`git worktree remove --force`,
  `git branch -D`, `git worktree prune`). También las copias de fusión (como `fobs`) una vez subida la rama. No se
  dejan copias «por si acaso»: la rama subida o el commit ya lo guardan.
- Carpetas de prueba (`--data-dir`, salidas de `kdrive`/`idrive`, capturas): se borran al acabar la prueba.
- Al terminar una tanda de agentes y antes de dar el trabajo por cerrado, `git worktree list` y espacio libre.
  Los agentes lo llevan en su encargo: borrar sus datos temporales al terminar.
## Compilar y ejecutar

- Solo con `./x.ps1 <argumentos de cargo>` desde PowerShell en la raíz de `Octavo`
  (`pwsh -NoProfile -File ./x.ps1 run -p folio-app -- <args>`). `cargo` a secas no encuentra el enlazador
  de MSVC y Git Bash rompe el enlazado.
- `./x.ps1 worker` compila `folio-meeting-worker` (release, directorio `E:\fmw`) y lo copia junto a
  `folio.exe`. Usa whisper-rs `=0.16.0` con Vulkan; habla NDJSON por stdio.
- `./x.ps1 test --workspace` antes de cada commit.
- Nightly local de Windows: `tools\windows\nightly.ps1 [-Instalar] [-Abrir]` (instalador hecho con `folio-setup --pack`
  en `target\nightly`, sin firmar; ver `docs/ACTUALIZACIONES.md`).
- CI parcial (tools/ci/scope.sh): a mano, Actions › CI › Run workflow con «paquetes» (`core store app`…) y «sistemas»
  (`windows macos linux android`); o en el mensaje de un commit fuera de `master`, `[ci: core store]` y
  `[ci-sistemas: linux]`. En `master` siempre corre entera; una ejecución parcial no guarda caché.
- Máquinas Mac de GitHub (2026-12-14): son pocas a la vez y a veces no hay. Por eso la Release no espera a
  nadie (dueño, 2026-12-15): cada sistema se publica, con su entrada del índice, en cuanto termina
  (`publish-<sistema>` → `tools/ci/publish.sh`, uno a la vez con `queue: max`; el primero crea la versión), y en `cloud/**` solo se hace el instalador de macOS si el
  commit dice `[instalador-mac]` (la CI sigue compilando y probando macOS). Un job atascado se relanza con
  `gh run rerun <id> --failed`.
  Ningún sistema espera a otro para publicarse: en una Nightly, lo de los demás es lo de la anterior hasta que llega lo suyo (`publish.sh`, 2026-12-29).
  Release de solo algunos sistemas (dueño, 2026-12-20): Actions › Release › Run workflow con «Sistemas» (`windows`,
  `macos linux`, `android`, `web`, `cloud`…). Con «todo», en cualquier canal (dueño, 2026-12-26): instaladores, APK, web e imagen
  de Docker con los ficheros del servidor. Sobre un commit nuevo, la Nightly conserva los instaladores de los otros sistemas de la anterior.
- **Lo que solo hace la Release se ensaya en la CI** (2026-12-27, tras un día de Nightlies que no salían): `tools/ci/release-check.sh` publica los cinco sistemas contra un
  GitHub de mentira, en cada CI. Un paso nuevo de publicar, firmar o comprobar entra también ahí. Antes de decir al dueño que lance una Release, esa CI en verde.
  Fusionar algo que cambie `.github/workflows` con una Release en marcha impide publicarla (403 de GitHub).
- Folio para Linux se compila en Ubuntu 24.04, nunca en `ubuntu-latest` (2026-12-27): lo hecho en una Ubuntu más nueva no abre en las anteriores.
  Hace falta glibc 2.39 o posterior; lo comprueba `tools/ci/glibc.sh` en la CI y en la Release.
- Caché de GitHub (2026-12-14): 10 GB por repositorio y se borra lo más viejo. Solo `master` guarda caché
  (`save-if`); las demás ramas leen la suya. La CI compila con `CARGO_PROFILE_DEV_DEBUG=line-tables-only`.
  Que quepan (2026-12-29: Windows y macOS no encontraban nunca la suya): `lean.sh` antes de `rust-cache` y `cache-end.sh` al final del trabajo; una caché por
  trabajo que de verdad la necesite (`shared-key` para leer la de otro) y `caches.sh` borra las viejas y dice cuánto ocupan. En un trabajo de la CI, siempre
  los mismos paquetes (`$PACKAGES`, `tests-of.sh`): con otro `-p`, cargo recompila cientos. La web y la herramienta que firma se compilan una vez por Release (`page`, `signer`):
  un `publish-*` solo sube ficheros.
  whisper.cpp se compila para cualquier PC (`GGML_NATIVE=OFF` en `release.yml` y `x.ps1`, comprobado con `tools/ci/any-cpu.sh`): si no, sale a la medida del
  procesador de GitHub y las reuniones se cierran en los demás.
  sherpa-onnx descarga sus librerías a `target/sherpa-onnx-prebuilt`, fuera de `target/worker`, y la caché no las
  guarda: antes de compilar el worker, `tools/ci/sherpa-prebuilt.sh <dir>` hace que su script vuelva a descargarlas si faltan (issues #64 y #68: rust-cache deja la carpeta `lib` vacía y el script de sherpa la daría por buena).
- El ejecutable `target\debug\folio.exe` queda bloqueado mientras corre: cerrar tu propio proceso
  (comprobando PID y ruta) antes de compilar y reabrirlo después con `--open-largest` para el dueño.
- Fusionar trabajo de agentes: `git merge --squash <rama>`, resolver conflictos conservando ambos lados,
  tests, commit, compilar, quitar el worktree y la rama. Ojo con `git add -A` en la raíz: puede meter
  `.claude/worktrees/...`; usar `git add -A crates docs`.
- Mensajes de commit terminan con `Co-Authored-By: Claude Fable 5.2 <noreply@anthropic.com>` (o el modelo
  que corresponda).

## Probar en la app

- **Todo el flujo de una vez** (dueño, 2026-12-19): se abre la app **una sola vez** y se recorre el flujo entero
  hasta el final, con todas las capturas que hagan falta (`snap:` en la misma `-Seq`). Nunca abrir, hacer un
  paso o una captura, cerrar y volver a abrir para el siguiente: gasta recursos y tiempo. Solo se reabre si la
  prueba es justo eso (reinicio, segunda instancia, recuperar tras un cierre) o si la app se ha caído.
  Vale también para los subagentes: ponerlo en sus encargos.
- Guiones en `tools/ui-test/` (PID propio, `PrintWindow` + `PostMessage`):
  - `kdrive.ps1 -Exe -ExeArgs @('--data-dir',…) -Out -Seq -Wait`: una ventana. Verbos separados por `|`:
    `click:x,y`, `hold:x,y` (pulsación lenta), `move:x,y` (pasar el ratón sin pulsar), `rhold:`, `drag:`, `scroll:x,y,n`, `key:N`, `text:`,
    `enter`, `esc`, `wait:ms`, `snap:nombre`, `size:w,h`, `min`, `restore`.
  - `drive4.ps1`: lo mismo más segunda ventana (flotante de reuniones): `inactive` / `active` (simula
    perder o recuperar el foco), `snappop:nombre`, `pophold:x,y`.
- En Linux, `tools/ui-test/drive.sh` (pantalla propia con Xvfb): los mismos verbos y además los atajos con Ctrl, Alt y Mayús.
- En Windows, las teclas modificadoras no se pueden simular: los atajos con Ctrl/Alt/Shift los prueba el dueño a mano.
- `PrintWindow` no recoge lo que dibuja Windows (esquinas redondeadas, sombra).
- Variables de entorno de prueba: `FOLIO_AUTO_NOTEBOOK=1`, `FOLIO_START_VIEW=tasks|graph|calendar|meetings`,
  `FOLIO_TEST_ONB_SCENE=<parte>[:pestaña]` (la escena del primer uso suelta; teclas en `onb_scene/preview.rs`),
  `FOLIO_TEST_PICK_HOME_IMAGE=<fichero>` y `FOLIO_TEST_HOME_HOUR=<hora>[,<horas por segundo>]` (cabecera de Inicio),
  `FOLIO_FAKE_MEETING=1` (motor simulado, solo debug; `FOLIO_FAKE_MEETING_VOICES=a,b~,c` da huellas de voz falsas para «Voces conocidas»; con `FOLIO_FAKE_MEETING_RECOVER=1` ofrece una
  grabación recuperable, con `FOLIO_FAKE_MEETING_PROBLEM` simula un fallo o, con `=silent`, audio del sistema
  sin señal, y con `FOLIO_FAKE_MEETING_AUDIO=1` deja un WAV sintético para reproducir, saltar silencios y
  recortar), `FOLIO_MEETING_FILES`,
  `FOLIO_MODELS_DIR`,
  `FOLIO_QUILL_FAKE=1` (Quill con el proveedor falso, solo debug; `FOLIO_QUILL_FAKE_MODEL`, `_DELAY_MS`, `_AS=<proveedor>`),
  `FOLIO_QUILL_FAKE_PRICE=<entrada>,<salida>` (US$ por millón) y `FOLIO_QUILL_FAKE_EUR=<US$ por euro>` (gasto estimado),
  `FOLIO_TEST_DOCS=1` (pruebas de `folio-llm` contra las páginas oficiales de contexto y precios),
  `FOLIO_QUILL_FAKE_MODELS` (un guion por pregunta; guiones `fake-tool:<nombre>[:<json>]|…`, `fake-tool-badjson:`,
  `fake-tool-loop:`, `fake-say:<texto>` con `\n`, `fake-notools`, `fake-error-tools`), `FOLIO_QUILL_FAKE_TAINT`, `FOLIO_QUILL_FAKE_CONTEXT=<tokens>` (contexto del modelo falso, para llegar a la compactación en pocas preguntas), `FOLIO_QUILL_LEARN_FAST=1`
  (aprender en segundos), `FOLIO_QUILL_FAKE_LEARN_MS` (lo que tarda cada pasada del aprendizaje falso), `FOLIO_TEST_PC_BUSY=<fichero>` (debug: el equipo cuenta como ocupado mientras exista el fichero y la memoria de Quill
  se pausa; `pc_load.rs`), `FOLIO_QUILL_TEST_SERVER=http://127.0.0.1:<puerto>` (proveedores reales contra un
  servidor de imitación), `FOLIO_TEST_NO_KEYRING=1`, `FOLIO_TEST_HEALTH=1` (debug: el archivo de la libreta se comprueba al segundo de abrir), `FOLIO_TEST_PASTE_TEXT=<fichero>`, `FOLIO_TEST_AREA_DRAFT`,
  `FOLIO_TEST_OEMBED=http://127.0.0.1:<puerto>` (solo debug: las consultas oEmbed de la vista previa de `embed`/`spotify` van a `/youtube`, `/vimeo` y `/spotify` de un servidor local; ver `embed_preview.rs`),
  `FOLIO_TEST_ONENOTE_DIR=<carpeta>` (muestras públicas de OneNote para `onenote_samples_from_env`), `FOLIO_TEST_SAVE_TEMPLATE=<fichero>` y `FOLIO_TEST_PICK_TEMPLATE=<fichero>` (exportar e importar una plantilla), `FOLIO_TEST_PICK_ICON=<fichero>` (icono propio), `FOLIO_TEST_PICK_MODEL=<fichero>` («Importar desde un fichero» de modelos), `FOLIO_BACKUP_DIR` (los guiones de `tools/ui-test` ya lo mandan a una carpeta temporal), `FOLIO_QUILL_IDLE_SECS`, `FOLIO_QUILL_SLEEP_SECS=<s>` (la mascota se duerme antes), `FOLIO_START_VIEW=quill`, `FOLIO_SEED_DIR` + `FOLIO_SEED_PAGES` (libreta de prueba),
  `FOLIO_LLM_WORKER` / `FOLIO_LLAMA_DIR`,
  `FOLIO_CAL_EXPORT_DIR`, `FOLIO_DEBUG_SAVE_DIR`, `FOLIO_TEST_PASTE_URL`, `FOLIO_TEST_PASTE_EMPTY`,
  `FOLIO_TEST_NO_CLIPBOARD=1`, `FOLIO_FAKE_SYSCAL=<json>` (calendario del sistema simulado; cada evento admite `attendees`), y el actualizador contra un servidor local (solo debug):
  `FOLIO_UPDATE_TEST_BASE=http://127.0.0.1:<puerto>`, `FOLIO_UPDATE_TEST_KEY=<clave pública>` y, opcionales,
  `FOLIO_UPDATE_TEST_VERSION`, `FOLIO_UPDATE_TEST_EDITION=nightly`, `FOLIO_UPDATE_TEST_INSTALL=<fichero falso>`
  (se sustituye como un AppImage); índices hechos con `folio-sign index` + `sign` y una clave temporal.
  Avisos de fallo (solo debug): `FOLIO_DEBUG_PANIC=<ms>` hace que el hilo de la interfaz entre en pánico
  ese tiempo después de abrir la ventana; `FOLIO_DEBUG_ERROR=<ms>`, un pánico en un hilo de fondo (error
  que no cierra Folio y se avisa al momento); `FOLIO_TEST_SAVE_REPORT=<fichero>` sustituye el «Guardar como…»
  del informe.

## Trampas conocidas de GPUI 0.3.0

- **Robo de foco:** los menús y popovers sobre un editor necesitan
  `.capture_any_mouse_down(|_, window, _| window.prevent_default())`. Probar con pulsación lenta (`hold:`).
- **Fondos de diálogos:** el telón necesita `.occlude()` o la rueda y el ratón llegan a lo de detrás.
- **Scroll que no se mueve:** un contenedor `overflow_y_scroll` que es `flex` en fila estira al hijo y nada
  desborda. Hacerlo columna y dar `flex_none()` al hijo.
- **Actualizar una ventana desde su propio clic:** si la vista de una ventana llama a la app y la app
  intenta actualizar esa misma ventana, falla. Diferir con `cx.defer` (ver `meeting_popup.rs`).
- **Ventanas sin marco:** no pintar esquinas redondeadas propias con fondo opaco (salen blancas); llenar la
  ventana y pedir el redondeo a Windows (`round_corners` en `meeting_popup.rs`).
- **Sin texto en macOS:** `gpui_platform` necesita la función `font-kit` en macOS (está en
  `crates/app/Cargo.toml`); sin ella usa `NoopTextSystem` y la ventana sale sin ningún texto. La prueba de
  humo de macOS en CI falla si vuelve a pasar.
- `WindowKind::PopUp` es siempre encima y no se puede cambiar en caliente. No hay atajos globales.

## Dónde está cada cosa (`crates/app/src`)

- Chrome y pantallas: `chrome.rs`, `screens.rs`, `settings_view.rs`.
- Extensiones (solo preparación, issue #23): registro en `folio_core::extensions` (tipos de bloque, comandos
  `/`, importadores, exportadores); la app lo lee por `registry.rs`. Nada de listas cerradas nuevas de
  tipos o comandos en la interfaz: preguntar al registro. Contrato en `docs/EXTENSIONES.md`.
- Editor: `page.rs`, `fold.rs` (enlaces y menciones plegados), `block_cards.rs`. Abrir un enlace con Ctrl+clic, en cualquier sitio donde se escriba: `follow.rs`. Imágenes dentro de columnas: `composite_pictures.rs`.
- Captura rápida: `capture.rs`, `dateparse.rs` (Ctrl+Shift+T).
- Tareas y Kanban: `tasks.rs`, `kanban.rs`, `kanban_board.rs`, `kanban_sheet.rs`, `kanban_view.rs`. Las
  tarjetas son los bloques `task` de la página; en una página con tablero no se muestran como filas. Una casilla
  suelta (`todo`) **no es una tarea** salvo que tenga fecha o prioridad (dueño, 2026-12-16). Día y hora: `task_when.rs`;
  descripción de la tarea: `CompositeView` en `Mode::Document`. La hoja va en la capa 0 para que sus menús salgan encima.
- Calendario: `calendar_view.rs`, `cal_data.rs`, `cal_composer.rs`; núcleo en `folio-core::calendar`;
  tablas `cal_calendars`, `cal_events`, `cal_sources`, `cal_source_items` (migración 6).
- Registro y avisos de fallo: crate `crates/log` (`folio-log`; en la app `crate::diag` lo reexporta), que
  usan todos los crates. Registro en `<datos>/logs` (5 × 4 MB = 20 MB), siempre detallado (Debug incluido; sin interruptor,
  decidido por el dueño el 2026-12-15), puente del crate `log` (gpui, wgpu…), líneas repetidas agrupadas.
  Cada fallo lleva el porqué (`err(&e)`, estado HTTP, `LlmError::detail`, código de salida, tamaños,
  duración); texto técnico con `text()`, limpiado y sin nada con pinta de clave. **El registro va en inglés**
  (eventos `"area: what happened"`, campos y palabras; decidido por el dueño el 2026-12-15); la interfaz, en español. **Nunca** títulos, notas,
  chats, memoria, transcripciones ni eventos: tamaños e ids. Reglas al principio de `crates/log/src/lib.rs`.
  Los procesos hijos (worker de reuniones, llama-server, Copilot, servidores MCP) pasan su stderr al
  registro. `crash.rs` (marca de sesión, gancho de
  pánico, informes en `<datos>/informes`), `crash_ui.rs` (diálogo y sección de Ajustes › General).
- Reuniones: `meeting.rs`, `engine.rs` (`MeetingEngine`), `engine_worker.rs`, `meeting_models.rs`,
  `meetings_hub.rs`, `meetings_glue.rs` (hoja de nueva reunión), `meetings_ui.rs`, `meeting_page.rs`,
  `meeting_live.rs`, `meeting_popup.rs` (ventana flotante), `meeting_settings.rs`, `meeting_prefs.rs`,
  `meeting_card.rs`; crates `crates/meeting` (captura con cpal, descarga de modelos) y
  `crates/meeting-worker`.

## Estado y pendientes (2026-12-10)

Entregado en `master`: bloques nuevos, vista de grafo, enlaces plegados, captura rápida, Kanban con hoja de
tarea, calendario (ICS), reuniones con motor real, y los arreglos de calidad de Reuniones (selectores de
dispositivo e idioma, scroll de Ajustes, hoja que bloquea el fondo, ventana flotante rehecha).

Sin verificar o verde:

- **Reuniones, bloque 1 del repaso** (2026-12-14, detalle en `docs/PLAN_MIGRACION.md`, fase 5): silenciar
  micrófono y audio del sistema al grabar (protocolo del worker 4: recompilar con `./x.ps1 worker`), «En
  pausa» visible, tipo de marcador desde cualquier sitio, renombrar la reunión (sincronizada con la página),
  editar y quitar marcadores después, borrar la reunión o su audio.
- **Reuniones, bloques 2 y 3** (2026-12-14, mismo sitio): avisos de micrófono silenciado y de audio del
  sistema sin señal, disco y horas en la barra y la ventana flotante, notas con hora, corregir la transcripción (texto, hablante, borrar línea), saltar
  silencios, búsqueda sobre la barra, recortar y exportar el audio (`meeting_audio.rs`), asistentes del
  evento como hablantes (`ItemData.attendees`), lector cifrado con salto. Protocolo del worker 5:
  recompilar con `./x.ps1 worker`. Campos de texto de varias líneas: un solo componente, `TextArea` (`textarea.rs`: ajuste, `.multiline()`,
  `.chat()`); `TextField` es solo de una línea y contraseña. Asistentes de macOS «solo compila».
- **Reuniones** (pasada de calidad hecha el 2026-12-10: niveles en vivo en la hoja, «Página vinculada» como
  selector, reproducción por trozos, ventana mínima 960×600, descarga de modelo probada de principio a
  fin). Queda: grabar y transcribir con el motor real y con un dispositivo no predeterminado (solo lo puede
  probar el dueño); nivel del audio del sistema a cero en algunas pruebas con las dos fuentes; recuperar
  una grabación interrumpida con el motor real sin ver en la app; esquinas de la ventana flotante en
  pantalla; precisión con voz real; en libretas cifradas el audio se descifra entero en
  `E:\fmw` en la raíz del disco (las
  rutas largas rompen la compilación de Vulkan). «Al resumir» en la retención se queda visible por decisión
  del dueño aunque no borre hasta que exista Quill. «Sin página» del mockup no se hace: una reunión vive
  en un bloque de una página.
- **Hablantes y bandeja** (entregados el 2026-12-10; el dueño dio por hecha la separación de hablantes ese
  día, con mejoras para más adelante: no reabrirla sin que la pida): al detener, el audio del sistema se separa en
  «Hablante 1..N» (`crates/meeting/src/speakers.rs`, sherpa-onnx en CPU, bloques de 20 min, líneas
  partidas donde cambia la voz; interruptor «Separar hablantes» en Ajustes › Reuniones; umbral con
  `FOLIO_DIAR_THRESHOLD`; protocolo del worker en versión 3). 2026-12-16: pyannote community-1 comparado con
  grabaciones reales (AMI, VoxConverse) no gana; sherpa sigue por defecto (cifras en `crates/meeting/eval/`).
  «Voces conocidas» (aprobada por el dueño, revierte «sin perfiles de voz»): huellas por libreta, cifradas
  (`crates/store/src/voices.rs`, `crates/meeting/src/voices.rs`, `voices.rs`, `voices_settings.rs`); protocolo 8.
  Ajustes › Reuniones va en subpáginas (`meeting_settings::MeetingsPage`). Folio queda en la bandeja (`tray.rs`,
  `shell.rs`, `instance.rs`, `autostart.rs`). Queda para el dueño: una llamada real larga con más de
  cuatro personas, grabación en vivo, el icono y el menú de la bandeja con ratón de verdad, «Bloquear
  ahora» desde la bandeja y el arranque real con Windows.
  El icono de la bandeja es el de la app (`folio_icons::rgba`) desde el 2026-12-14. Fallos vistos al sacar capturas: en un tablero dentro de una página, una columna con tres o más
  tarjetas corta la última. (La semana del calendario que abría a la 01:00 se arregló en `cloud/calendario`.)
- **Copias de seguridad** (entregadas el 2026-12-10): `crates/store/src/backup.rs` (un `.foliobackup`, ZIP
  con manifiesto y SHA-256, instantánea coherente, la cifrada sigue cifrada), `backups.rs`, `backup_ui.rs`,
  `file_assoc.rs`. Automáticas por libreta (activadas, intervalo que elige el usuario, guarda 10), restaurar
  siempre como libreta nueva, papelera de libretas de 30 días, extensión asociada a Folio en Windows y
  ruta pasada a la instancia abierta. Pruebas con `FOLIO_BACKUP_DIR` y `FOLIO_TEST_ASSOC_EXT`. Sin
  verificar: cancelar una copia en curso en la app, una cifrada de verdad por la interfaz, la copia al
  bloquear, que la ventana suba al frente al recibir un fichero.
- **Desbloqueo rápido** (PR #12, `cloud/desbloqueo-rapido`; diseño en `docs/DESBLOQUEO_RAPIDO.md`):
  `quick_unlock.rs` + `quick_unlock/{windows,macos,linux,none}.rs`. Una clave del sistema envuelve la DEK en
  una ranura externa; la DEK nunca se guarda fuera. Cambiar la contraseña lo apaga; papelera y borrado borran la
  entrada; nada en las copias. Linux probado en CI (gnome-keyring, Xvfb) y a mano; macOS: llavero probado en CI,
  Touch ID solo compila; Windows Hello solo compila: los pasos para el dueño están en el documento.
- **Importar una libreta solo crea una libreta nueva** (dueño, 2026-12-19): dentro de una libreta, «Importar páginas…»
  acepta solo `.md`, `.txt` y `.csv` sueltos; OneNote, Notion, Obsidian, una carpeta o un ZIP se ofrecen como libreta
  nueva (`impex_ui.rs`, `Phase::IsNotebook`). Plan de Obsidian: `docs/PLAN_OBSIDIAN.md`.
- **Obsidian** (dueño, 2026-12-19, plan en `docs/PLAN_OBSIDIAN.md`): «Página incrustada» como bloque nuevo que muestra
  la página dentro de la página, en vivo (por defecto; en Ajustes › Editor se puede ver como enlace). El lienzo tiene
  que poder hacer lo de Obsidian (tarjetas de página, de enlace, Markdown, lados de las flechas, grupos): «importante».
  Hecho (2026-12-19, rama `claude/obsidian`): importador de bóvedas (`interop/src/obsidian.rs`), bloque `pageEmbed`
  (`page_embed*.rs`, vista reutilizable `PageEmbedView`), lienzo con tarjetas de página (editable dentro), enlace y
  archivo, notas en Markdown, flechas por lados, grupos y colores (`canvas_cards.rs`), y `.canvas` al importar y
  exportar (`interop/src/jsoncanvas.rs`). Resaltado (`==texto==`, `=={green}texto==`) y color de
  letra (`~={red}texto=~`, `Marks::ink`, Ctrl+Shift+L; 2026-12-29), los dos con los nueve colores de Notion, que valen también para el color y el fondo de un bloque
  (`look.rs`); poner y quitar un color, siempre con `folio_core::paint` (ordenador y móvil). Detalle en `docs/PLAN_OBSIDIAN.md`.
  Enlaces a un bloque: `folio://open/<página>#<bloque>` (`mention::block_uri`, `target_of`), «Copiar enlace al bloque»
  en el menú del bloque, `@Título#` en el buscador, importar y exportar `nota#^id` / `nota#Título`. Arrastrar una página
  de la barra lateral: a un lienzo, tarjeta de página (`canvas_cards::drop_zone_at`); al texto de una página, enlace
  (con Alt, página incrustada; `page_ext.rs`). Un grupo se arrastra también desde su fondo vacío (Mayús: rectángulo).
  Complementos al importar: Dataview como código, Tasks (fecha y prioridad), Excalidraw con su imagen exportada.
- **Importar de otras aplicaciones** (dueño, 2026-12-28; plan en `docs/PLAN_IMPORTAR.md`): hechos los ZIP de Notion, en Markdown (`interop/src/notion_rows.rs`)
  y en HTML (`notion_html.rs`, el recomendado: trae más), Evernote (`evernote.rs`, sin probar con un `.enex` real) y la pantalla «¿De dónde vienes?»
  (`impex_ui/from.rs`). «Conectar con Notion» (opción aparte; `connect/src/notion.rs` copia el espacio en `<datos>/importing/notion`, `interop/src/notion_api.rs`
  hace la libreta, `impex_ui/notion.rs`): el permiso, en el llavero solo mientras dura; se corta y sigue. Probado con el Notion del dueño (2026-12-29); pruebas con
  `FOLIO_TEST_NOTION=http://127.0.0.1:<puerto>` (debug). **Una tabla en varios sitios** (las vinculadas de Notion): bloques `database` con el mismo `syncGroupId` y, los vinculados, su `dbPlace`; léela siempre con `Database::parse_in(texto, place_in(&extra))`. Todos los pasos de importar y exportar comparten marco (dueño, 2026-12-28): `impex_ui/frame.rs`
  (paisaje con «de dónde ⋯ Folio», título grande) y `ended.rs` (el final: cifras, y plegado lo que cambió o se quedó fuera); un paso nuevo entra en `rank` y `before`. Word (`word.rs`, `omml.rs`), Google Keep (`keep.rs`) y Trello (`trello.rs`), hechos (2026-12-29); los reconoce `others.rs` por su contenido. Keep, Trello y Google Docs, sin una exportación real. Siguen: Logseq y Roam.
- **El diseño de Notion en Folio** (dueño, 2026-12-29, maqueta aprobada `crates/ui/mockup/diseno/`; detalle en `docs/PLAN_IMPORTAR.md`): gráficos, columnas con
  cualquier bloque, bases de datos sin marco con grupos y sumas, avisos con bloques dentro y paneles. Lo que decide va en `folio_core::database::{chart, layout,
  panel}`. Las vistas que se enseñan como pestañas son `Database::tabs()`, nunca `views` (ahí están también las de los paneles). Un tipo de vista nuevo entra en
  la app, en `ui/Data.kt`, en `interop` (`html.rs`, `pdf.rs`) y en `notion_api.rs`.
- **Lo que Notion tenía y Folio no** (dueño, 2026-12-29: perder cosas al importar «es inadmisible»; detalle en `docs/PLAN_IMPORTAR.md`): relaciones entre tablas,
  resúmenes y fórmulas con el idioma de Notion, fechas con hora y fin, personas, lugares, formularios, mapas y la fila dentro de su página (`rowOf`). Una base de datos
  se lee siempre con `Store::database(&bloque)` (trae lo que tiene alrededor, `Database::around`), nunca con `parse` a secas: sin eso, sus relaciones no dicen nada. Lo
  escrito en un lado de una relación lo lleva al otro el almacén. Una aplicación nueva que se importe no pierde nada que Folio pueda tener: primero se añade a Folio.
- **Importar y exportar** (entregado el 2026-12-10): crate `crates/interop` (`folio-interop`),
  `crates/store/src/bulk.rs`, `impex_glue.rs`, `impex_ui.rs`. Exporta página, subárbol o libreta a
  Markdown (con marcadores `<!-- folio … -->` para lo que Markdown no expresa), HTML y PDF (printpdf);
  importa Markdown/Obsidian y el ZIP de Notion. Entradas: menú de la página, menú de libretas y pantalla
  de nueva libreta. Pruebas con variables de entorno en lugar de los selectores nativos. OneNote (2026-12-19,
  `onenote.rs`): `.one`, `.onetoc2`, `.onepkg` y el ZIP de la web, sin internet; detalle en el plan. Sin verificar:
  una exportación real de Notion (solo un ejemplo hecho a mano), cancelar una exportación, una libreta
  cifrada de verdad, los selectores de fichero nativos. El PDF no lleva enlaces entre páginas, no parte
  palabras y una fila larga de tabla no se divide.
- **Avisos de fallo** (PR #6, `cloud/avisos-de-fallo`): registro local sin datos privados, informe tras un
  pánico (el escritor vacía su cola desde el gancho: antes se perdía hasta 2 s de texto), ofrecido una vez
  al volver a abrir, y aviso al momento de los errores que no cierran Folio, si «Informes de fallo» está
  encendido (apagado por defecto; sin servidor, nada se envía), plantillas de avisos en
  `.github/ISSUE_TEMPLATE`. Probado a mano bajo Xvfb; probado en CI: prueba de humo (pánico y error en
  vivo) en Linux y macOS, pruebas unitarias en los tres. Sin ver en Windows ni en un Mac, ni con «Reducir
  movimiento», ni con una libreta cifrada. El dueño tiene que crear las etiquetas `fallo` y `petición`.
- **Bloques que faltaban** (PR #13, `cloud/ecuaciones-y-diagramas`, 2026-12-13): ecuación y Mermaid
  (`crates/formula`, `formula_view.rs`), columnas y botón de plantilla (`composite_*.rs`), base de datos
  (`folio-core::database`, `crates/app/src/database/`), lienzo (`folio-core::canvas`, `canvas_*.rs`) y Drive
  (`drive_*.rs`); mismo JSON que la app antigua. Probados en Linux bajo Xvfb; Windows y macOS solo en CI. Ya
  no queda ningún tipo de la app antigua como tarjeta genérica salvo `spotify`/`systemMedia` (integraciones).
  Página de prueba con los bloques que se quieran: `FOLIO_SEED_DIR` + `FOLIO_SEED_BLOCKS=<jsonl>` en la
  prueba `seed_blocks_data_dir`. Detalle y pendientes en `docs/PLAN_MIGRACION.md`.
- **Atajos con modificadores** en toda la app (Alt+flechas, Ctrl+Z en el tablero, Ctrl+clic en enlaces,
  Ctrl+Shift+T, Ctrl+Shift+B): los tiene que probar el dueño.
- **Kanban:** tema claro en pantalla completa y en Tareas, reducir movimiento, límites del tablero de
  Tareas (agrupar por página es solo lectura, sin reordenar ni añadir), título de tablero fijo, recurrencia
  personalizada como RRULE en crudo, recurrencia/inicio/recordatorio y reordenar o borrar subtareas sin
  probar en la app.
- **Calendario:** fases 1 y 2 en `cloud/calendario` (PR #19, ver el plan).
  - Ficha de evento: `cal_sheet.rs` y `cal_edit.rs`.
  - Series: `folio-core::calendar::repeat` y `series`.
  - Calendarios propios: `cal_own.rs`.
  - Avisos de eventos: `cal_alarms.rs`.
  - Varios días e inicio de semana.
  - Cuentas Google/Microsoft/CalDAV: investigación en `docs/INVESTIGACION_CALENDARIOS_CUENTAS.md`.
    Decidido (2026-12-12): cualquier cuenta (también Microsoft 365 con dominio propio), lectura y escritura,
    Teams/Zoom/Meet, claves en el llavero del sistema o cifradas en la libreta. «Notas diarias» se quita.
    Microsoft lo registra el dueño (ID en `docs/REGISTRO_MICROSOFT.md`). Hecho: iCloud y CalDAV con
    Ajustes › Integraciones (`integrations_view.rs`, `cal_account_dialog.rs`, `cal_accounts.rs`,
    `acct_secrets.rs`, `crates/secrets`), edición de eventos de cuenta y aviso de conflicto
    (`cal_conflict.rs`). Probado contra Radicale. Microsoft (`cal_oauth.rs`, `folio-core::calendar::graph`):
    probado contra un servidor falso (`FOLIO_MS_TEST_AUTHORITY`/`_GRAPH`), sin cuenta real todavía. Google (2026-12-26,
    `folio-core::calendar::google`, `cal_oauth.rs`): hecho, contra un servidor falso (`FOLIO_GOOGLE_TEST_AUTHORITY`/`_API`); «Próximamente» hasta que el
    dueño lo registre (`docs/REGISTRO_GOOGLE.md`; variables de Actions `FOLIO_GOOGLE_CLIENT_ID`/`_SECRET`).
    La sincronización la lleva la app (`cal_sync.rs`): al abrir la libreta y cada minuto lo que toca,
    con cualquier pantalla; botón «Sincronizar» en la cabecera del calendario.
  - Calendario del sistema (2026-12-14, `cloud/calendario-sistema`, `docs/CALENDARIO_SISTEMA.md`): solo
    lectura, como cuenta sin secreto (`syscal.rs` + `syscal/{macos,windows,linux}.rs`); macOS EventKit y
    Windows almacén de citas «solo compila» (Windows puede necesitar identidad de paquete), Linux Evolution
    Data Server probado en CI; pruebas con `FOLIO_FAKE_SYSCAL=<json>` (debug).
  - Hecho después (2026-12-13): arrastrar una repetición pregunta el alcance; las barras de varios días se
    arrastran y se estiran; Inicio («Próximos eventos», captura de evento) y eventos en Ctrl+K.
    - Vista «libre/ocupado» con la libreta bloqueada (instantánea solo en memoria, `cal_snapshot.rs` y
      `cal_locked.rs`), avisos sin contenido con ella bloqueada y avisos de tareas con hora (fase 4).
      Sin verificar: con ratón en Windows y macOS, tema claro y «Reducir movimiento», y ver el aviso del
      sistema en pantalla (en Linux solo se comprobó el texto lanzado).
    - Reuniones desde el calendario (fase 3, `cal_meet.rs`): «Unirse y grabar» / «Grabar reunión» en la
      tarjeta, «Crear reunión desde este evento» en la ficha, aviso al empezar, nota preparada antes,
      pregunta al pasar la hora de fin (nunca se detiene sola), «Grabar sin preguntar» por calendario
      (apagado) en Ajustes › Reuniones › «Desde el calendario». 11.4 «Llamada detectada» en
      `cloud/deteccion-llamadas`: `crates/meeting/src/calls.rs` (quién usa el micrófono; Linux probado con
      PipeWire, Windows y macOS solo compilan) y `call_detect.rs` (tarjeta, aviso, Ajustes › Reuniones ›
      «Detección de llamadas», encendida por defecto). Con `FOLIO_FAKE_MIC_USERS=<fichero>` (debug) se
      prueba sin llamadas.
      Las tarjetas van abajo a la derecha, encima de los avisos. Lo ya avisado (aquí y en `cal_alarms.rs`)
      se recuerda al reiniciar (`notified.rs`, solo hashes). Una vez movida con «Solo este» conserva su
      nota (`cal_meet::replacement`, sin escribir nada). Las notas se abren en pestaña nueva salvo que el
      usuario elija «La actual» en Ajustes › Reuniones.
- **Notas** (2026-12-15, rama `claude/cool-rubin-rh9yde`, detalle en el plan): arrastrar y mover en el
  árbol, carpetas, renombrar en línea, icono, portada, descripción, propiedades y etiquetas en la cabecera.
  Probado en Linux bajo Xvfb; Windows y macOS sin probar.
- **Grafo:** estados de error, vacío y bloqueo.
- **Editor y ventana** (2026-12-16, `claude/editor-zen-historial`, detalle en el plan): modo zen (F11), historial
  atrás/adelante (`nav_history.rs`), pegar Markdown como bloques, embeds con vista previa (`embed_preview.rs`,
  `FOLIO_TEST_OEMBED`), bloquear página (`locked`) y matemáticas en línea `\( \)` (`inline_math.rs`). Ctrl+V,
  Alt+flechas y botones 4/5 del ratón los prueba el dueño; `kdrive.ps1` añade `xback:`/`xfwd:`.

Después: Quill, conectores (Outlook/Jira), selector amable de recurrencia, límite de caché de imágenes
remotas y bloqueo de redirecciones locales, «Abrir al inicio», papelera de libretas, reproductor de medios.
