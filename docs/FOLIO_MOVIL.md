# Folio en el teléfono

Android primero (C6 de `PLAN_FOLIO_CLOUD.md`); iOS después, con el mismo núcleo. Maqueta: `crates/ui/mockup/movil/index.html`.

## Piezas

| Dónde | Qué es |
|---|---|
| `crates/mobile` (`folio-mobile`) | El núcleo del teléfono: libretas, cuenta y sincronización detrás de llamadas que Kotlin puede hacer. Sin interfaz. Es el mismo `folio-store` y `folio-sync` del escritorio |
| `tools/folio-calls` | Escribe el lado de Kotlin de esas llamadas (UniFFI). No se versiona: lo hace Gradle al compilar |
| `android/` | La app: Kotlin y Compose, nativa. Iconos y letras salen de `crates/ui/assets`; los textos, de `crates/i18n` (`mobile.ftl` y los que ya había) |
| `tools/ci/android.sh` | Recorre la app entera en un emulador contra un Folio Cloud de verdad |

- Todas las llamadas del núcleo bloquean: en la app van por `Phone.calls`, una detrás de otra, nunca en el hilo de la interfaz.
- Un texto nuevo de la app va en `mobile.ftl`, en los seis idiomas, y se pide con `tr("mobile-…")`; la prueba de `folio-i18n` lee también los `.kt`.
- **Escribir:** lo que se escribe se guarda con el texto del que se partía (`write_text(base, text)`), y lo que llega de otro equipo en la misma
  línea se junta con lo que aún no se ha guardado (`merge`). Un bloque nuevo lleva el identificador que le da la app.
- **Secretos:** cada uno en un fichero cifrado con una clave del Keystore del teléfono, que no sale de él. Nada va a las copias de Google.
- **Certificados:** los comprueba Android (`crates/sync/src/vouch.rs`), con los que haya añadido la persona; el nombre, el núcleo. Un servidor de
  casa se acepta por su código, comparándolo con el del panel, igual que en el escritorio.

## Qué hace hoy

Entrar o crear la cuenta (con clave de recuperación y servidor propio), usarla sin cuenta, traer y abrir libretas (también con contraseña).
El marco es el de la maqueta: secciones arriba que se deslizan (Inicio, Tareas, Calendario y Reuniones), árbol y panel de página como cajones, barra de abajo
configurable, «+» que se abre en Tarea y Página, paleta al tirar hacia abajo y pestañas.

- **Inicio y Tareas:** paisaje, tareas de hoy, recientes; Hoy, Próximas, Todas y Tablero. Una tarea se desliza (Mañana, Hecha), se arrastra en el
  tablero y se toca para verla entera: día, hora, prioridad, estado, descripción, subtareas, etiquetas, asignado y si está bloqueada. La captura entiende la línea («Llamar mañana a las 10») con el mismo código que el
  escritorio (`folio_store::dateparse`).
- **Páginas:** icono, portada, etiquetas, ruta, esquema, historial con restaurar, enlaces, favoritas (viajan con la libreta) y papelera. Se escriben
  texto, títulos, listas, casillas, tareas, citas, avisos, desplegables, código, separadores e imágenes del teléfono, con deshacer y rehacer.
- **Grafo** (`graph.rs`, `ui/Graph.kt`): el de toda la libreta, desde la paleta. Las posiciones las calcula el núcleo
  con el mismo código que el escritorio (`folio_store::{graph_layout, graph_model}`).
- **El árbol** sale al deslizar hacia la derecha desde cualquier sitio de Inicio o de una página (`Drawer.kt`), no solo desde el borde, que es del «atrás» de Android.
- **Escribir a mano (S Pen):** el campo guarda solo lo escrito, sin letras escondidas, y no se toca mientras el teclado compone; el Retroceso al
  principio de un bloque se oye en la `InputConnection` (`Blocks.kt`, `Backspace`). Prueba: `Pictures.handwriting`.
  Tras un Intro, el campo que se escribe es el mismo y baja con el cursor (`PageState.split`, `Line.key`): si se cambia por otro, el teclado
  pierde las letras que llegan antes de enterarse.
- **Gestos sobre un bloque:** deslizar a la izquierda lo selecciona (con el cursor dentro, a los dos lados, lo sangra); mantener pulsado abre su menú y, si se mueve, lo arrastra.
- **Borrar la cuenta** (`Settings.kt`, `Leave`): dice qué se pierde y pide la contraseña; las libretas del teléfono se quedan. Quien entra antes de la
  fecha puede conservarla. Con libretas que usan otros, antes hay que pasarlas.
- **Ajustes** (de este teléfono): tema, acento, títulos, idioma, barra y gestos. Se guardan en `Likes.kt`.

Una tarea con hora (o con «Recordarme») avisa a su hora con la app cerrada, y al tocar el aviso se abre su página. Lo que aún no tiene
pantalla se enseña con su nombre y no se puede cambiar.

**Sin hacer:** iOS entero. Lo que falta no se enseña. Los nueve colores del menú de un bloque son
los del resaltado; los de lo seleccionado (letra y resaltado), en la barra del editor, en «Color de letra». Color, fondo y tamaño del bloque: «Apariencia», en el menú del bloque.

## Inicio

`ui/Home.kt` (la cabecera), `ui/HomeParts.kt` (los módulos y «Personalizar Inicio»), `ui/Landscape.kt` (el paisaje) y `crates/mobile/src/home.rs`. Qué módulos hay, cómo
se llaman y qué listan es común con el escritorio (`folio_interop::home`). El orden es solo de los teléfonos (`phone/homeParts`); la escena, el color, el
movimiento, el reloj y la ciudad se comparten con el ordenador. La imagen propia es una copia en este teléfono. El tiempo se pide a MET Norway solo con Inicio
delante, y la respuesta se guarda en `weather.json`. Para verlo: `Pictures.homeParts`.

## Compartir

- Como en el escritorio (maqueta `crates/ui/mockup/compartir/`): `crates/mobile/src/share.rs`, `People.kt`, `ui/People.kt`. Invitar por correo o con enlace,
  permisos, comprobar el código, pasar la propiedad, quitar, abandonar, aceptar (con contraseña propia si la libreta la tiene) y rechazar. Un enlace se
  pega en Libretas › «Tengo un enlace», o se toca en cualquier app cuando el servidor conoce la firma de Folio (ver «Passkeys y enlaces»).
- El teléfono del propietario también deja entrar a quien ha aceptado (`Inner::settle`), con la app abierta o en su sincronización de fondo.
- Una libreta aceptada aparece en la lista y se baja al tocarla. Una abandonada se queda en el teléfono y no vuelve a subir sola (fichero `alone` en
  su carpeta; Ajustes › «Sincronizar esta libreta»).
- De los demás se ven las caras y, en la página, sus cursores. Pruebas: `--test two_phones sharing` y `Pictures.people`.
- Equipos: Ajustes › «Equipo» (`crates/mobile/src/team.rs`, `Crews.kt`, `ui/Crews.kt`): quién está, invitar, papeles, quitar, salir, responder a una
  invitación (también por enlace) y elegir la contraseña propia de una libreta. También crearlo, pasarle libretas y elegir quién ve cada una.
- Calendario conjunto: se enciende en «Compartir» y cada calendario propio se enseña desde la hoja «Calendarios».

## Publicar páginas

`crates/mobile/src/publish.rs`, `Pages.kt`, `ui/Publish.kt`; lo mismo que en el ordenador (`docs/FOLIO_CLOUD_CRIPTO.md`, «Páginas publicadas»).

- «…» de la página › «Publicar…»: con enlace (cifrada) o para cualquiera, dirección, subpáginas, nombre, si se puede duplicar, «Actualizar» y «Dejar de publicar». Ajustes › «Publicado» las enseña todas.
- «Actualizar sola»: al salir de la página, al dejar Folio y al abrir la libreta, no mientras se escribe.
- Un enlace de página en «Tengo un enlace» ofrece «Duplicar en mi Folio», en la libreta abierta.

## Quitar y eliminar libretas

Libretas › «…» de cada una (`crates/mobile/src/shelf.rs`, `NotebookMenu` en `ui/Start.kt`):

- **Eliminar** una que solo está en el teléfono, o **quitar de este teléfono** una que está en la nube: va a la misma papelera de libretas del
  escritorio (30 días; «Papelera de libretas» sale abajo si hay alguna). Traer otra vez de la nube una que está en la papelera la saca de ahí.
- **Eliminar de Folio Cloud**: pide la contraseña de la cuenta; la copia del teléfono va a la papelera y, si se restaura, es solo de este teléfono
  (ficheros `gone` y `alone` de su carpeta). Los demás equipos conservan la suya.
- **Salir** de una compartida por otra persona. Con una reunión grabándose no se quita ninguna.
- Al quitarla se van también sus avisos y lo que enseñaba el widget. Pruebas: `--test two_phones taking` y `Pictures.notebooks`.

## Libretas con contraseña

- **Crear** una con contraseña enseña una vez su clave de recuperación (`Folio::create_locked`); se abre con la contraseña, la clave o la huella.
- **Huella** (`crates/mobile/src/quick.rs`, `Finger.kt`; Android 11 o posterior): como en el escritorio (`docs/DESBLOQUEO_RAPIDO.md`), una clave al azar
  envuelve la de la libreta en una ranura de su cabecera (`folio-quick/1/app.folio.android/…`). El teléfono guarda esa clave al azar cifrada con otra del
  Keystore que solo funciona justo después de la huella y que Android anula si se añade otra huella. Activarla pide la contraseña. Se enciende al abrir la
  libreta o en Ajustes › Libreta.
- **Se cierra sola** al volver después de los minutos que diga la libreta («Bloqueo automático», 15 de serie; «al minimizar» es aquí un minuto,
  o hacer una foto la cerraría). Su contenido no sale en la lista de apps abiertas (Android 13 o posterior).
- La huella de verdad no se puede probar aquí: **sin probar en un teléfono**. Lo demás, `--test quick` y `Pictures.locked`.

## Quill

`crates/mobile/src/quill.rs` (proveedores, permisos, consentimiento), `quill/chat.rs` (la conversación), `quill/run.rs` (una pregunta), `quill/nano.rs`;
en Kotlin, `Quill.kt`, `ui/Quill.kt` y `Gemini.kt`. Es el mismo Quill del ordenador (`folio-quill`): citas, herramientas, tarjeta de permiso con tres
opciones, deshacer por cambio, chat temporal y memoria. Los chats se guardan igual que en el ordenador (`crates/app/src/quill/backend.rs`): **quien
cambie el formato en un sitio lo cambia en el otro**.

- **Con qué contesta:** la clave del usuario (Mistral, OpenAI, Claude, Gemini…), que solo está en el Keystore, o **Gemini Nano**.
- **Gemini Nano** (ML Kit GenAI Prompt API, <https://developers.google.com/ml-kit/genai/prompt/android>): lo guarda y ejecuta Android, sin conexión.
  Entran unos 4.000 tokens con la respuesta incluida, así que solo contesta: sin herramientas, no cambia nada. Solo con Folio delante. Folio cuenta
  con el recuento del propio modelo y recorta la respuesta si hace falta. Si el teléfono no lo tiene, se dice.
- **Condiciones de Google** para usarlo: la app no puede estar dirigida a menores de 18 ni ser probable que la usen, y hay que decir que ML Kit envía
  a Google datos de uso (nunca el contenido). Lo segundo se dice en Ajustes › Quill; lo primero lo decide el dueño antes de publicar.
- **Buscar en la libreta** es por palabras: el teléfono no hace vectores.
- **Antes de enviar nada a la nube**, cada libreta lo permite una vez por proveedor (`settings.notebook`, viaja con la libreta).
- **Varias conexiones** del mismo proveedor, el nivel de contexto de cada una (`folio_quill::levels`) y **herramientas de otras apps** por MCP
  (`folio_quill::ext_mcp`, `quill/{conns,apps}.rs`, `ui/QuillApps.kt`): solo servidores con dirección, cada uso con permiso y el secreto en el Keystore.
- **No está:** Copilot ni los programas MCP del ordenador. Aprende recuerdos por su cuenta solo con un modelo de la nube o con la clave del usuario (`quill/learn.rs`), elegido en «Qué usa cada cosa».
- **Pruebas:** `cargo test -p folio-mobile --test quill` (sin red) y `Pictures.quill` (pantallas). Gemini Nano de verdad solo se puede probar en un
  teléfono que lo tenga: **sin probar**.

## Dibujar con el lápiz

El lienzo se ve entero en su página (`BoardCard`) y se abre al tocarlo (`BoardScreen`, `BoardView`): bolígrafo, marcador, goma, seleccionar, mover
y «+» (texto, página, imagen, foto, formas y grupo). Lo seleccionado se arrastra, se estira por su esquina, se gira por el punto de arriba (se
para cada 15 grados), se duplica, se une con una flecha, se agrupa, se bloquea,
cambia de color o de orden y se borra; con el dedo en vacío, un rectángulo elige varios. Una flecha se elige para cambiar
su estilo, sus puntas y su nombre. En «+», las plantillas del escritorio. Cada acción es un `CanvasAct` (`draw.rs`) y un paso de
deshacer. Colores: los del tema, como en el escritorio, los últimos usados, cuatro paletas y uno a medida (`ColorSheet.kt`). «Pantalla completa»
esconde también las barras del teléfono; «Ocupar toda la página» es la misma opción del escritorio (`fullPage`). El
lápiz guarda la presión en `pressures` del trazo, y el grosor sale de `Stroke::widths` en `folio-core`, igual en todos los equipos. Con el
botón del lápiz apretado, o con su goma, se borra; los móviles de Samsung lo dicen con acciones propias (211, 212 y 213), que
`PenButton` traduce antes de que lleguen a nadie. La primera vez que se usa un lápiz, los dedos pasan a mover el lienzo («Dibujar con
el dedo» lo cambia). Falta: curvar una flecha a mano y tarjetas de enlace o archivo nuevas. Probado con un lápiz simulado
(`Pictures.drawing`), no con uno de verdad.

## Archivos, tablas, bases de datos, ecuaciones y diagramas

El núcleo está en `crates/mobile/src/rich.rs`; la interfaz, en `ui/Things.kt` y `ui/Data.kt`.

- **Archivos**: se añaden desde «Insertar» o compartiéndolos desde otra aplicación (cualquier tipo). Al tocarlos se abren en la aplicación que haya; un audio
  suena en la página. Fuera de la libreta solo hay una copia mientras hace falta (`Lent.kt`, en la caché): se borra al cerrar la libreta y al arrancar.
- **Tablas**: se escribe en la propia celda; debajo salen añadir y quitar fila y columna. El formato es el de `folio-core::table`, el mismo del escritorio.
- **Tableros** (`kanban.rs`, `ui/Kanban.kt`): el núcleo es el del escritorio, que ahora vive en `folio_interop::{kanban, task_block}`. Una tarjeta se mantiene
  pulsada y se suelta en su sitio; una columna se toca para cambiar nombre, color, lugar y límite; agrupar, ordenar y columnas ocultas, en el botón de arriba.
- **Bases de datos**: en la página, sus primeras fichas; al tocarla, entera (`Place.Data`), con sus vistas, buscar, fichas nuevas y propiedades. Tabla y tablero se
  ven como tales; calendario, galería y cronología, como lista. Filtros y orden se respetan, pero se cambian en el escritorio.
- **Ecuaciones y diagramas** (`folio-formula`): dibujados con los colores del tema; al tocarlos, su código con el dibujo al lado.
- **Columnas y botón de plantilla** (`inner.rs`, `ui/Inner.kt`): las columnas se ven una debajo de otra; al tocar una se escribe en su hoja. El botón pone lo que tiene
  debajo, en un solo paso de deshacer, y con el lápiz se cambia. Marcadores, contenido web y páginas incrustadas llevan a su sitio.

### Dentro de la página (2026-12-27)

`crates/mobile/src/pdf.rs` y `ui/Media.kt`. «Ver en la página» y «Como archivo», en el menú del bloque, como en el escritorio
(campo `inPage`): el vídeo y el audio se ven ahí de serie, el PDF no.

- **Vídeo y audio**: el reproductor de Android sobre una copia prestada (`Lent`), que se hace al tocar «Reproducir» y se borra al
  dejar de verse. Suena uno solo a la vez. Velocidad, silencio y pantalla completa.
- **PDF**: en la página, una hoja y las flechas; entero (`Place.Paper`), con zoom, buscar, elegir texto manteniendo pulsado y
  copiarlo, y traer a la página los subrayados o todo el texto. Lo dibuja `folio-pdf`, el mismo del escritorio.
- Probado con las pantallas simuladas (`Pictures.media`) y la prueba del núcleo; ningún vídeo se ha visto en un teléfono.

## Compartir hacia Folio y fotos

`SharedActivity` recibe texto, enlaces, imágenes y cualquier otro archivo de otras apps y se los pasa a la única ventana de Folio (una segunda abriría la libreta dos
veces); `SharedSheet` pregunta si van a la bandeja de entrada o a una página. No lee rutas de fichero ni direcciones del propio Folio. «Hacer
una foto» usa la cámara del teléfono, sin permiso propio. Las fotos giradas por EXIF, y las HEIC, se guardan derechas y en JPEG.

## Widget y accesos

Maqueta: `crates/ui/mockup/widgets/`. Seis, en `Widgets.kt` (datos y ajustes de cada uno) y `WidgetLooks.kt` (cómo se ven):

- **Tareas** (`TodayWidget`: el nombre no se cambia, Android recuerda por él los ya puestos): hoy y atrasadas, 7 días o un tablero. **Agenda**: eventos y
  tareas de dos semanas. **Página**: una fija, con sus casillas. **Folio**: todo, para una pantalla entera. **Quill** y **Crear**: abren Folio en su sitio
  (`Phone.ask`, `ui/Doors.kt`: cámara y dictado). Las acciones de un widget con una libreta elegida la abren antes.
- **Ajustes por widget** (`WidgetActivity.kt`, `ui/WidgetSheet.kt`, `Wish`): libreta (la última abierta, todas o una), qué enseña y aspecto. Se abre al ponerlo
  (en Android 12 o posterior, solo «Página», que necesita saber cuál), con el engranaje y, en «Quill» y «Crear», manteniéndolo pulsado.
- **Lo que se escribe**: un fichero por libreta en `noBackupFilesDir/widgets`, solo con lo que usan sus widgets; se borra cuando nadie lo usa, al quitar la libreta
  del teléfono o si se le pone contraseña. De una con contraseña, solo los días y las horas de sus tareas y los días de sus eventos, para contarlos, y solo
  cambia mientras está abierta; no se puede elegir una página ni un tablero suyo.
- **Otra libreta que no es la abierta**: `crates/mobile/src/widgets.rs`. `aside` la lee y escribe sin abrirla ni cambiar cuál es la última; `visit`, además, la
  sincroniza (`Meanwhile` lo hace con las de los widgets, una detrás de otra).
- Un widget no se desliza: caben las filas que caben y «Y N más». Solo admite las vistas de `RemoteViews` (un `View` a secas no se dibuja).
- «Página de Folio» (Ajustes › Uso): cómo dejar el widget en una página propia del inicio. Los dos primeros pasos son del inicio de cada móvil; Folio solo puede
  pedir el tercero (`requestPinAppWidget`). El inicio de los Pixel no documenta cómo poner una página antes de la principal.

Lo que lee Android por su cuenta va en `res/values*/widget.xml`; el resto, en `mobile.ftl`. Pruebas: `Pictures.widget`, `wishes`, `doors`, `folioPage` (de una en
una) y `--test widgets`. Al mantener pulsado el icono: tarea, página y buscar.

## Ver las pantallas sin teléfono

`Pictures.kt` (Robolectric) abre la app con el núcleo compilado para el PC, llena una libreta y guarda cada pantalla en oscuro y en claro, para
ponerlas junto a la maqueta. Sin `folio.host` se salta. No prueba el teclado, ni los gestos de verdad, ni los emojis nuevos: eso, el emulador.

```
cargo build --lib -p folio-mobile
cd android
./gradlew :app:testDebugUnitTest -Pfolio.host=$PWD/../target/debug -Pfolio.pictures=/tmp/pantallas
```

La CI las pasa en Linux (`android-screens`) y deja las capturas como artefacto. En Windows, `Pictures.notebooks` se salta su último paso: allí no se
mueve la carpeta de una libreta abierta.

## Calendario

- `crates/mobile/src/calendar.rs` y `ui/Calendar.kt` / `ui/EventSheets.kt`. Semana (o mes, tocando el nombre) y día por horas, con las tareas
  de ese día. Tocar una hora vacía enseña dónde iría el evento; tocarlo otra vez lo crea. Mantener pulsado y arrastrar lo cambia de hora.
- Se crean y cambian los eventos de los calendarios de la libreta, con repetición (este, este y los siguientes, todos) y avisos. Los de cuentas y
  suscripciones llegan de los otros equipos y aquí solo se ven. «Unirse» abre Teams, Zoom, Meet… «Unirse y grabar» no está: el micrófono de una llamada es de la otra app.
- Repeticiones: las habituales; una hecha a medida en el escritorio se respeta, pero aquí no se edita por partes.
- **Cuentas y suscripciones** (2026-12-27): «Conectar calendarios», desde la hoja «Calendarios» y desde Ajustes. iCloud, CalDAV, Microsoft y Google (cuando esté
  registrado), y calendarios por dirección ICS. Lo que decide es de `crates/accounts` (`folio-accounts`), el mismo crate que usa el escritorio;
  `crates/mobile/src/accounts.rs` lo da a Kotlin y `Linked.kt` lo mantiene al día: al abrir la libreta, cada minuto lo que toca (solo con Folio delante), tras
  cada cambio y, sin Folio delante, cuando corre `Meanwhile.kt`. Los eventos de una cuenta se crean, mueven y borran como los de la libreta; si el servidor
  tenía otra versión, gana la suya y se avisa encima del calendario («Recuperarla»). El acceso se guarda cifrado con el Keystore y **no viaja**: en cada
  aparato se inicia sesión. Los calendarios de otra persona o de otro equipo siguen siendo solo para ver.
- Pruebas de cuentas: `crates/mobile/tests/accounts.rs` (servidor de imitación; con `FOLIO_TEST_CALDAV`, `_USER` y `_PASSWORD`, contra uno de verdad) y
  `Pictures.calendarLinks`. Entrar con Microsoft o Google desde el teléfono, sin probar.
- Prueba: `two_phones::a_calendar` y `Pictures.calendar`.

## Integraciones

- Jira, GitHub, GitLab, Trello y YouTrack en los dos sentidos, y avisos a Slack, Teams y Discord, como en el escritorio: Ajustes › Integraciones y, en un tablero,
  «Traer tareas de…» (`ui/Links.kt`). Lo que decide es de `folio_connect::desk`, común a los dos; `crates/mobile/src/links.rs` (`LinkDesk`) lo da a Kotlin.
- La conexión va en la libreta y la clave, solo en este teléfono: una conexión hecha en otro equipo pide aquí la suya. A un canal avisa un solo aparato, el último
  en el que se conectó.
- `Desk.kt` mira lo que toca al abrir la libreta, cada 20 s con Folio delante y 4 s después de un cambio; en segundo plano, con lo demás (`Meanwhile.kt`).
- Probado contra un GitHub y un canal de imitación (`crates/mobile/tests/links.rs`, `Pictures.links`). Con cuentas de verdad, sin probar.

## Música

Spotify, con la aplicación propia de cada persona allí (`crates/mobile/src/music.rs`, sobre `folio-music`; `Music.kt`; `ui/Music.kt`): elegir, reproductor, cola,
letra (LRCLIB), dónde suena, módulo de Inicio y «Reproducir» en los bloques `spotify`. Todo es de este teléfono (`<datos>/music.json`; el permiso, en el
almacén de claves). Nada de esto llega a Quill ni al asistente: lo prohíben las normas de Spotify.

Folio no hace sonar nada: manda en la aplicación de Spotify, del teléfono o de otro equipo. Sin probar con una cuenta de verdad ni en un teléfono.

### Play Protect

Bloquea al instalar cualquier APK descargada de internet que nombre `RECEIVE_SMS`, `READ_SMS`, el acceso a los avisos o el de accesibilidad
([normas](https://developers.google.com/android/play-protect/warning-dev-guidance)). Folio pedía el de los avisos para «Suena en otras aplicaciones»: se quitó
el 2026-12-27, en el teléfono solo está Spotify. `tools/ci/android-signed.sh` no deja publicar una APK con ninguno.

## Reuniones

- `crates/mobile/src/meeting.rs`, `Meetings.kt` (servicio, reproductor) y `ui/Meetings.kt`. Es el motor del escritorio (`crates/meeting`: diario en disco,
  frases, marcadores, recuperar) con otra fuente de audio (`source::fed`) y Whisper dentro de la app (`whisper.rs`, función `whisper`), sin worker. El modelo
  de la reunión vive en `folio-core::meeting`; el resumen, en `folio_quill::meeting_ai`.
- **Solo el micrófono**, 16 kHz mono. `Recorder` es un servicio en primer plano de tipo `microphone` (`dataSync` si solo transcribe): sigue con la pantalla
  apagada, con pausa y parar en su aviso, que nunca dice el título. En pausa suelta el micrófono. Si otra app lo tiene, Android da silencio y se dice.
- **Modelos** Base (81 MB), Small (190 MB) y Tiny (77 MB) en Ajustes › Reuniones, los oficiales y comprobados por SHA-256. Sin modelo se graba igual y se
  transcribe después. Procesadores sin `dotprod` y `fp16` solo graban.
- **Hablantes** (2026-12-27, `crates/mobile/src/voices.rs`): al acabar, las voces del micrófono se separan con sherpa-onnx, como en el PC
  las del sistema (`folio_meeting::sherpa`, común; `session::Split` dice de qué pista). Sus dos modelos (36 MB) se descargan en Ajustes ›
  Reuniones. En la reunión, tarjeta «Voces»: oír unos segundos, poner nombre (y recordar la voz), «¿Es Ana?» y deshacer. «Voces conocidas»
  (`Place.Voices`): cambiar nombre, fusionar, olvidar. Lo que decide es de `folio_quill::voices`. Los cuatro interruptores se comparten
  entre equipos (`meet/speakers`, `meet/voices…`). Las dos bibliotecas pesan unos 29 MB por procesador sin comprimir; las trae el
  guion de `sherpa-onnx-sys` y Gradle las copia. Quill Cloud, si transcribe, dice él quién habla.
- El audio y el texto se guardan en la libreta al acabar; mientras, en `<datos>/meetings/<id>`. **Ese audio en curso no va cifrado** (como en el escritorio):
  se borra al guardarse. Una libreta con contraseña no se cierra sola mientras se graba.
- El resumen es siempre con el botón, con el modelo que use Quill en el teléfono.
- Whisper para Android se compila con `android/cmake/android.toolchain.cmake`: la caja `cmake` no pasa las variables `ANDROID_*`.
- Pruebas: `--test meetings` (las palabras salen de `<datos>/ears.txt`; con `<datos>/voices.txt`, quién habla se sabe por el volumen), `Pictures.meetings`, `Pictures.voices` y, con Whisper de verdad,
  `FOLIO_EAR_SAMPLE=<wav de 16 kHz mono> cargo test -p folio-mobile --features whisper --test meetings whisper`. **Sin probar en un teléfono:** el micrófono,
  la velocidad y la batería.

## Teclado, ratón y ventanas (2026-12-27)

`Keys.kt`: los atajos del escritorio (Ctrl+K, N, J, W, D, B, I, E, Z, Y, L, coma y Tab; Ctrl+Mayús+T, H, S, Z y Tab; Alt+flechas; Esc). Van antes que el texto
que se escribe. Los cambiados en el PC no se leen. Botón derecho: `Modifier.rightClick`, junto a cada `onLongClick`. El manifiesto declara
los cambios de densidad y de tamaño, para que pasar a DeX no reinicie Folio. Prueba: `Pictures.keyboard`.

## Tableta, plegables y ventanas (2026-12-27)

Maqueta aprobada: `crates/ui/mockup/tableta/`. `shapeOf` (`ui/Wide.kt`) decide con el tamaño de la ventana, nunca con el aparato:

- **Menos de 600 de ancho, o de 480 de alto:** el teléfono, también tumbado.
- **De 600 a 840:** riel de iconos; el árbol, el panel de la página y Quill salen por encima.
- **Desde 840:** barra lateral entera (se puede recoger), panel y Quill al lado, barra de estado. Si no caben los dos y la página, el panel espera a Quill.

En una pantalla nueva, `shapeNow()` dice cuál toca y `Modifier.middle(max)` pone su ancho máximo. Pestañas y «≡» en `Strip`: en una ventana de DeX van en
su barra (Android 15 o posterior). Un plegable medio doblado parte la pantalla por el pliegue (`creaseNow`). Al cambiar de tamaño nada se vuelve a cargar.

Arrastrar (`ui/Drag.kt`): entre bloques cae donde marca la línea; fuera de una página, se pregunta dónde. Una página del árbol se suelta como enlace y sale a otra
aplicación como texto. Los ficheros, con el permiso que presta la otra aplicación.

Prueba: `Pictures.wide` (1280×800, 800×1280, 832×748, 1340×786 y vuelta al teléfono). Sin probar en una tableta, un plegable ni DeX.

## Bandeja de entrada

Es una página como las demás: donde cae lo que se apunta sin decir dónde. No tiene botón propio; al crear una tarea se elige página y se
recuerda la última (`Likes.into`).

## Avisos y segundo plano

- **Avisos** (`Reminders.kt`): los pone el teléfono, sin servidor. Cada vez que se leen las tareas se apunta qué hay que avisar
  (`Notebook::reminders`, con la misma regla que el escritorio) y Android despierta la app para el siguiente. Reiniciar, cambiar de
  hora o de país y actualizar la app los vuelven a poner. El permiso se pide la primera vez que hay algo que avisar.
- De una libreta con contraseña, el aviso solo dice «Tienes una tarea»: fuera de la libreta cifrada no se escribe nada de ella.
- **Con la app cerrada** (`Meanwhile.kt`): cada 30 minutos más o menos, con conexión y batería, trae la última libreta abierta. Cuándo
  exactamente lo decide Android. Una con contraseña se queda cerrada.

## Compilar

Hace falta Rust con `aarch64-linux-android` (y `x86_64-linux-android` para el emulador de un PC), Java 21 y el SDK de Android con el
NDK 28.2.13676358 (Android Studio los instala).

```
cd android
./gradlew :app:assembleDebug                      # app/build/outputs/apk/debug/app-debug.apk
./gradlew :app:assembleDebug -Pfolio.abis=x86_64  # para el emulador
```

La de depuración es **Folio Nightly** (`app.folio.nightly`): otra app, con sus datos y el servidor de pruebas. `release` es `app.folio`.

- Pruebas del núcleo: `cargo build -p folio-cloud` y `cargo test -p folio-mobile` (dos teléfonos contra un servidor de verdad).
- Release: cada Nightly, Beta y Estable lleva `…-android-arm64.apk` (Actions › Release; «Sistemas» `android` para solo esto). Todas,
  también la Nightly, van firmadas con la clave de abajo: sin ella no se publica nada para Android, y se comprueba que es esa (`tools/ci/android-signed.sh`).
- CI: Actions › CI con «Sistemas» `android`. Deja el APK (`folio-android`) y las capturas (`android-pictures`).

## Passkeys y enlaces

`crates/mobile/src/passkey.rs` y `Passkeys.kt` (Credential Manager, https://developer.android.com/identity/passkeys): entrar, añadir y quitar. Lo que da
la PRF se saca de la respuesta en Rust y no llega al servidor. Android solo deja usar las passkeys de un dominio, y abrir sus enlaces, a la app cuya
firma dice ese dominio en `/.well-known/assetlinks.json`; el servidor, además, solo acepta el origen `android:apk-key-hash:…` de esa firma. Si falta
algo de eso, la app no enseña las passkeys (`folio_sync::passkey::for_android`), y el enlace de una invitación abre el navegador.

Lo que hace falta (la clave se creó el 2026-12-27 y su huella ya está en el paso 1):

1. La huella, que es pública: `keytool -list -keystore folio.p12`, la línea SHA-256. Va en `crates/cloud-server/android-cert.txt`.
2. Una imagen nueva del servidor. Uno propio de pruebas puede añadir otra con `--android-cert <huella>`.
3. En producción las passkeys son de `folio.com.es`, no de `api.folio.com.es`: ese dominio tiene que contestar el mismo fichero con un 200, sin
   redirigir. La web de Cloudflare Pages ya lo lleva (`tools/web/build.sh`); basta con que `folio.com.es` sirva ese fichero.

Sin probar en un teléfono: que Google dé la PRF (si no la da, tras la passkey se pide la contraseña) y qué contesta cuando ya había una.

## Firma

La clave de las versiones es una y para siempre: Android no actualiza una app firmada con otra. La crea el dueño y vive solo en los secretos de
Actions, nunca en el repositorio. Gradle la toma de `FOLIO_ANDROID_KEYSTORE` (ruta del fichero, alias `folio`) y `FOLIO_ANDROID_KEYSTORE_PASSWORD`.
Sin ella, solo se puede instalar la de depuración, que se firma con una clave de cada máquina: para poner encima la de otra hay que desinstalar antes.

Creada por el dueño el 2026-12-27, con los dos secretos puestos. Así se hizo, una sola vez, en su PC (`keytool` viene con cualquier Java; pide la contraseña, que no se escribe en la orden):

```
keytool -genkeypair -storetype PKCS12 -keystore folio.p12 -alias folio -keyalg RSA -keysize 4096 -validity 10950 -dname "CN=Folio"
[Convert]::ToBase64String([IO.File]::ReadAllBytes("$PWD\folio.p12")) | Set-Clipboard
```

En GitHub, Settings › Secrets and variables › Actions: `FOLIO_ANDROID_KEY` (lo copiado) y `FOLIO_ANDROID_KEY_PASSWORD`. Con los dos, la CI
firma con ella también la de desarrollo, y los teléfonos se enteran de las versiones nuevas (`docs/ACTUALIZACIONES.md`, «Android»). **Guardar `folio.p12` y su contraseña en dos sitios**: sin ellos no se puede volver a actualizar la app.

## Asistente del teléfono (2026-12-24; segunda versión, 2026-12-28)

Maqueta: `crates/ui/mockup/asistente/index.html`. Quill se abre con el botón del asistente, encima de cualquier aplicación.

- **Ventana:** `AssistActivity` atiende `ACTION_ASSIST`, que basta para el papel de asistente
  (<https://source.android.com/docs/core/permissions/android-roles>). No se usa un `VoiceInteractionService`: en Android 10 y 11
  obligaría a dar también el reconocimiento de voz a las demás aplicaciones (desde 12 ya no; `docs/ASISTENTE.md`, «Oye Quill»). Estado en `Assistant.kt` (`Seen`), pantalla en `ui/Assistant.kt`:
  una píldora de 66 dp que solo crece para contestar, hasta media pantalla; hacia arriba, entera, y hacia abajo se cierra.
- **Quill y lo que saca:** `ui/QuillRig.kt`, con los números de la maqueta: gestos (`Pose`) y objetos (`Prop`). Un objeto nuevo es
  un caso de `Prop` con su dibujo. Todo en un lienzo, sin crear nada por fotograma, y parado si no se ve. `Pictures.rig` los pinta todos.
- **Sonidos:** `Chimes.kt`, hechos en el propio teléfono; en silencio no suenan.
- **Voz a texto:** `Voice` (`Hands.kt`) usa el reconocimiento del propio teléfono si lo hay (Android 12) y, si no tiene el
  idioma, el servicio de voz que tenga puesto el usuario. Desde Android 13 el micrófono lo abre Folio y se lo pasa
  (`EXTRA_AUDIO_SOURCE`); si el servicio no lo admite, vuelve a abrirlo él y se recuerda. Folio no guarda audio.
- **Texto a voz:** `Mouth.kt`, frase a frase mientras se escribe la respuesta; las palabras se marcan con `Marked(lit = …)`.
- **Lo que se pide al teléfono** lo entiende `crates/quill/src/orders.rs`, sin modelo ni red; una frase puede llevar varias órdenes.
  Una orden nueva: su caso en `Order`, sus frases en las pruebas del mismo fichero y lo que hace en `Hands`.
- **Siempre con un sí:** llamar y enviar un mensaje. Con «Lo pulso yo», decir «sí» no envía. Por SMS lo envía Quill (`SEND_SMS`, que se
  pide entonces); por WhatsApp y Telegram se abre con sus enlaces oficiales y el último toque es de la persona. Por dónde se escribe
  a cada uno se pregunta una vez y se cambia en la memoria de Quill (`QuillReach`). Nunca un permiso para leer mensajes, avisos ni
  accesibilidad.
- **Dónde estás:** solo si se elige «Donde esté», una lectura aproximada (`ACCESS_COARSE_LOCATION`), que se queda en el teléfono: de
  ella sale una ciudad de la lista de Folio y eso es lo único que viaja.
- **Tareas y eventos** usan los permisos de Quill (`tasks`, `calendar`). Si la respuesta no sale de las notas, se ofrece Google y, si la
  aplicación está y lo admite, Gemini.
- **Bloqueado:** nada de las notas ni de los contactos; solo el teléfono y, si se deja encendido, apuntar.
- **Libreta:** la que está abierta en Folio o la última; con contraseña y cerrada, pide abrir Folio.
- **«Oye Quill»** (2026-12-28, apagado de serie): `Oye.kt`; cómo va, lo que gasta y lo que falta por probar, en `docs/ASISTENTE.md`. Quien abra el micrófono en Folio
  lo dice con `app.oye.hold(quién, true)` y lo suelta con `false`. En Robolectric el micrófono no espera nunca: en las pruebas, un `Sound` de mentira.
- **Probado** con capturas (`Pictures.assistant`, `Pictures.rig`), `ChimesTest` y pruebas del núcleo. **Sin probar en un teléfono:** el botón
  lateral de Samsung, el micrófono propio, la voz y sus palabras marcadas, los sonidos y la vibración, el SMS, WhatsApp y Telegram de
  verdad, la ubicación, el teléfono bloqueado y la fluidez.

## Comentarios y chat (2026-12-26)

`crates/mobile/src/talk.rs`, `Talks.kt` y `ui/Talk.kt`: los comentarios de la página y el chat, en el panel de la página, con el punto de lo no leído y
«Comentar» en la barra del editor. Las palabras comentadas no se marcan en el texto y con Folio cerrado no hay aviso. Sin probar en un teléfono.
