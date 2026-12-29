# Quill como asistente: teléfono y ordenador

Encargo del dueño (2026-12-28). Maqueta aprobada: `crates/ui/mockup/asistente/index.html`; decisiones y porqués, en su `NOTAS.md`.
Este documento es el contrato entre las piezas y dice qué está hecho y qué está probado.

## Decidido

- Una píldora que solo crece para contestar. Quill con gestos y objetos, sonidos propios, voz del sistema.
- Internet pregunta la primera vez que hace falta. Se busca lo justo: lo que ya se sabe, lo buscado hace poco, una búsqueda y, solo si no
  basta, páginas.
- Mensajes: se ve antes; se envía al decir «sí» (de serie) o solo al pulsar. **Por dónde se escribe a cada persona se pregunta una sola vez**
  (dueño: «que nunca vuelva a mostrar eso»); se cambia o se olvida en la memoria de Quill. Si al pedirlo se dice la aplicación, manda lo dicho y no
  cambia lo recordado.
- **«Oye Quill»** (dueño: «que sea una opción activable o desactivable»): apagado de serie. Se reconoce en el aparato, sin guardar ni enviar audio.
- Nunca: accesibilidad, leer avisos ni leer SMS (Play Protect), clientes no oficiales de WhatsApp, coordenadas fuera del teléfono.

## Piezas

| Pieza | Dónde | Quién la usa |
|---|---|---|
| Qué se pide (`Order`, `orders(said) -> Vec<Order>`) | `folio_quill::orders` | teléfono y ordenador |
| Por dónde se escribe a cada uno (`Reach { name, number, via }` (en Kotlin, `QuillReach`), `Via`) | `folio_quill::reach`, en las preferencias de Quill, compartidas entre equipos | los dos |
| Cuándo buscar, permiso de la primera vez, lo buscado hace poco, ciudad | `folio_quill::{web, web_turn, prompt}` | los dos |
| Ciudad más cercana, sin red (`folio_weather::nearest(lat, lon)`) | `crates/weather` | teléfono |
| «Oye Quill» (`folio_meeting::wake`: PCM de 16 kHz mono → «lo ha dicho») | `crates/meeting` (sherpa-onnx, que ya va en los dos) | los dos |
| Ventana, gestos, sonidos y voz | `android/…/ui/Assistant.kt`, `ui/QuillRig.kt`, `Sounds.kt`, `Assistant.kt`, `Hands.kt` | teléfono |
| Lo mismo en el ordenador | `crates/app/src/assist/` | ordenador |

### `folio_quill::orders`

`Order` conserva sus casos. `Write { who, text, via: Option<Via> }` (`None`: no se ha dicho por dónde). Nuevos: `Power { what: Off | Restart | Sleep | Lock }` y
`Copied { ask }` («resume lo que he copiado»), solo del ordenador: en el teléfono son `Ask`. `orders()` parte «pon el móvil en silencio y una alarma a las
siete». Lo que viene detrás de una orden y no se entiende no se pierde: es `Rest { text }`, siempre la última, y se le pregunta a Quill después de hacer lo
demás («baja el volumen y dime qué tengo mañana»). Si lo que se entiende cierra la ventana (wifi, abrir algo), la frase entera va a Quill. `folio-mobile` los exporta con los mismos nombres.

`reply(said) -> Reply { Yes, No, Text { text }, By { via }, Other }`: lo que se dice ante un borrador, en los seis idiomas. La duda nunca es un sí.

Lo copiado del portapapeles es texto de fuera, como el de una web o una reunión (`Chat::taint`, `AskOptions::taint`): todo cambio que se pida en esa
conversación pregunta, aunque el permiso sea «Siempre». Un borrado permanente solo se confirma con su botón, y la barra lo dice.

### `folio_quill::reach`

`Via { WhatsApp, Sms, Telegram, Share }`. `find(&[Reach], said)`, `put`, `forget`. En `folio-mobile`: `Folio::quill_reach() -> Vec<QuillReach>`,
`quill_reach_of(name) -> Option<Reach>`, `set_quill_reach(Reach)`, `forget_quill_reach(name)`. Guarda también el número elegido, para no volver a preguntar cuál.

### Internet

- `QuillWeb.asked: bool`. Con internet sin decidir, la primera búsqueda saca la tarjeta de permiso del turno (`QuillCard`, regla `web`); «Permitir» la enciende con
  el buscador elegido (el del proveedor si tiene; si no, la búsqueda básica) y sigue sin repetir la pregunta. «Ahora no» sigue sin internet y se podrá volver a pedir.
- `Folio::set_quill_city(Option<String>)`: el nombre de la ciudad para las preguntas, nunca coordenadas. La tarjeta dice si hace falta (`needs_place`).
- `folio_mobile::city_near(lat, lon) -> Option<City>`.
- Gemini Nano no usa herramientas: Folio decide con él si hace falta buscar y le da los resultados ya leídos.

### «Oye Quill»

`folio_meeting::wake::{Wake, model()}`: `Wake::new(dir)`, `feed(&[i16]) -> bool`. El modelo se descarga al encenderlo, comprobado por SHA-256, como los de reuniones.

### `folio-hands` (`crates/hands`): lo que Quill hace con el ordenador

Sin interfaz ni GPUI, con un módulo por sistema detrás de la misma interfaz; todo lo que puede tardar se llama desde un hilo de fondo.

- `apps() -> Vec<Program { name, id }>`, `best(&[Program], said) -> Option<&Program>`, `open(&Program) -> Result<(), Failed>`.
- `volume(Sound) -> Result<u8, Failed>` con `Sound { Up, Down, Mute, Unmute, Set(u8) }`. La música, por `folio-music`.
- `power(Power) -> Result<(), Failed>` con `Power { Lock, Sleep, Restart, Off }`; apagar y reiniciar, solo tras un «sí» que pide quien llama.
- `files(said, most, &cancel) -> Vec<PathBuf>`: por nombre, con el buscador de cada sistema.
- `voices() -> Vec<Voice { id, name, lang }>`, `Speaker::say(text, &How { voice, lang, speed }, on: Fn(Said { Word(Range<usize>), End }))`, `stop()`.
- `chime(Chime { Listen, Done, Fail })`: las mismas notas que en Android (`Sounds.kt`).
- `Failed { NotHere, Refused, Other(String) }`: cada fallo dice qué pasó, para contarlo en pantalla.

### `crates/app/src/assist/`: Quill sobre cualquier programa

Una ventana propia (`WindowKind::PopUp`) con la píldora de la maqueta; abajo en Windows y Linux, arriba a la derecha en macOS. La abren el atajo global `quill`
(Ctrl+Alt+Espacio, apagado como los demás hasta que se encienda aquí o en Ajustes) y las entradas de la bandeja («Preguntar a Quill») y del menú (Ir › «Quill sobre cualquier programa»). Pregunta con el mismo
`QuillHub` que Folio, con sus permisos; con la libreta bloqueada hace lo que no la necesita. Se cierra con Esc y al pasar a otra ventana.

- **Es un añadido:** el chat de Folio no cambia. La píldora pregunta en una conversación propia (`QuillHub::apart`); «Abrir en Folio» la pone en pantalla. Si se
  cierra mientras contesta, la respuesta sigue por detrás, como las demás.
- `brain.rs` decide (sin ventana ni sistema, con sus pruebas), `view.rs` lo hace y `view/draw.rs` lo pinta. Lo del ordenador va por `hands.rs`.
- **Quill cabe siempre en su caja** (`rig::BOX`): con algo en la mano se dibuja más pequeño. Un gesto o una cosa nueva entra en `Pose::ALL` o `Prop::ALL` y lo mide
  `all_of_him_is_always_inside_his_box`; para verlos, `FOLIO_RIG_SHEET=<png> cargo test -p folio-ui rig_sheet -- --ignored`.
- **Los clics de fuera de la píldora pasan** al programa de debajo: forma de entrada en X11, `set_input_region` en Wayland, ventana transparente al ratón según dónde esté
  el puntero en Windows (`WS_EX_TRANSPARENT`) y macOS (`ignoresMouseEvents`).
- **Lo que se teclea mientras se abre** no se pierde en X11: el servidor retiene el teclado hasta que la píldora lo tiene (`x11::hold`, 0,9 s como mucho).
- Sin composición de ventanas (X11 sin compositor) sale una ventana recortada, sin luz.
- **Bloquear en macOS** usa una función privada del sistema (`crates/hands/src/sys/macos.rs`): no hay otra pública. Se queda así (dueño, 2026-12-28).
- Pruebas (debug): `FOLIO_ASSIST_FAKE=<fichero>` no abre, apaga ni envía nada y apunta ahí lo que habría hecho; `FOLIO_ASSIST_HEAR=<fichero>`, lo que «oye», una línea
  cada vez; `FOLIO_ASSIST_CLEAR=1`, como si hubiera compositor; `FOLIO_WAKE_WAV=<wav>`, lo que oye «Oye Quill» en vez del micrófono, una vez cada vez que
  el fichero aparece (lo renombra); `FOLIO_ASSIST_LOCKED=<fichero>`, sesión bloqueada mientras exista.

## Estado

- **Núcleo** (`folio_quill::{orders, reach, web_turn, web_need}`, `folio_weather::nearest`, exportado en `folio-mobile`): hecho y probado con proveedores y un buscador
  de mentira; sin probar con un buscador ni con Gemini Nano de verdad.
- **Ordenador**: hecho y visto en Linux (X11, Xvfb con y sin compositor), con órdenes, voz y proveedor de mentira. Windows y macOS, solo compila. Sin probar: micrófono,
  voz y WhatsApp de verdad, y Wayland con un compositor. La ciudad es la de «El tiempo».

### «Oye Quill»: medido (2026-12-28)

Motor en `folio_meeting::wake` (tres ficheros, 26,5 MB; en el ordenador, dentro del trabajador de reuniones, protocolo 11). Cifras, modelo y licencia en
`crates/meeting/eval/2026-12-28/oye-quill.md`. Con voces sintéticas que no se usaron para ajustarlo: 66 % sola, 90 % con una orden detrás; 0,7 falsos avisos por
hora de lectura en español. No llega al 85 % puesto como mínimo; el dueño, con las cifras
delante, lo quiere como un ajuste normal, apagado de serie.

**En el ordenador** (2026-12-28; `assist/ear.rs`, fila en `assist/settings.rs`): Ajustes › Quill › «En el ordenador» › «Oye Quill», apagado de serie y solo de ese
ordenador; también en el menú de la bandeja. Necesita la píldora encendida y usa el micrófono de Reuniones.

- **Encenderlo** baja el modelo (26,5 MB) con las descargas de Reuniones: comprobado, con «Cancelar» y «Reintentar», y con «Origen de los modelos» (la réplica vale también
  para él, y sus ficheros se pueden importar). La fila dice qué pasa: descargando, escuchando, sin micrófono, sin permiso, en pausa por una reunión, sin motor o motor antiguo.
- **Escucha** un trabajador de reuniones propio (unos 90 MB), también con Folio en la bandeja. Se cierra del todo durante una reunión, un dictado, mientras Quill piensa o habla y con
  la sesión del sistema bloqueada (`folio_hands::locked`), y vuelve solo. Si se cae o falta el micrófono, lo intenta a los 5, 10, 20… segundos (30 como mucho si es el
  micrófono, 5 minutos si no); si el equipo ha estado suspendido, empieza de nuevo.
- **Lo dicho detrás de la frase no se pierde:** al oírla (`heard`), el trabajador sigue guardando en su memoria desde el final de la frase (`Wake::end`) y el mismo
  proceso hace el dictado (`start` con `after_wake`), que no escribe nada en el disco. Si nadie lo pide en 5 s, lo tira. Con la píldora ya abierta, sigue en ella.
- Con el idioma de Reuniones en automático, la orden se escucha en el de la interfaz: es demasiado corta para que Whisper lo acierte.
- **Sin nada detrás** se cierra a los 5 s, en silencio.
- **Antes de mandarlo a la nube pide confirmación** (dueño, 2026-12-28), por si era un falso aviso: abierta con la frase, si lo primero no es una orden del equipo y contesta un
  proveedor de la nube, la tarjeta enseña lo entendido y «¿Se lo pregunto? Se enviará a …». Hasta el «sí» (dicho o con el botón) no se envía, no se guarda como chat ni se busca nada.
  Con «no», o con 8 s sin respuesta, se cierra en silencio y lo oído se olvida; si alguien sigue hablando de otra cosa, vuelve a preguntar una vez y a la segunda se cierra. Tras el sí
  no pregunta más en esa píldora. Si faltaba el permiso del proveedor, sale solo esa tarjeta. Tocar el micrófono o teclear también vale como que hay alguien: ya no pregunta. Mientras alguien habla, los 8 s no corren.
  - Las órdenes (temporizador, volumen, abrir…) y los modelos del equipo, directos. «Busca … en internet» también pregunta, con el nombre del buscador. Si un modelo del equipo quiere internet, pregunta antes aunque la web ya esté
    permitida (`WebHow::first`), sin guardar nada; con «no» contesta sin ella. Con el atajo o la bandeja no cambia nada.
  - En el código: `Known::confirm`, `Known::engine` y `Waits::Go` (`brain.rs`), `Pill::doubt` (`view.rs`).
- No cuenta como llamada detectada: `calls.rs` ya descarta el trabajador de Folio, y donde el sistema no dice quién (macOS 13) se descarta mientras escucha él.
- En la web no existe (`assist/none.rs`).
- **Probado** en Linux: el trabajador con voces sintéticas, el detector y Whisper de verdad, y la app con esos sonidos en lugar del micrófono. Sin probar con un micrófono, una voz ni una
  suspensión de verdad; Windows y macOS, solo compila.

**En Android** (2026-12-28; `Oye.kt`, `ui/Oye.kt`, `crates/mobile/src/wake.rs`): Ajustes › Asistente del teléfono › «Oye Quill», apagado de serie y solo de ese
teléfono. Sin probar en un teléfono y sin compilar todavía para arm64 (lo hace la CI).

- **Encenderlo** pide el micrófono y baja el modelo (27 MB, comprobado; se puede cancelar y reintentar). La misma ficha dice lo que falte: que Quill sea el asistente o
  abrirse sobre otras aplicaciones (`SYSTEM_ALERT_WINDOW`). Según el código de AOSP, esto último va con el papel de asistente desde Android 12; en 10 y 11 se pide siempre, y
  en los demás si no está. Android 9 no lo ofrece: allí el micrófono es de una sola aplicación.
- **`OyeService`**, servicio en primer plano de tipo `microphone` con un aviso callado y «Parar» (que lo apaga). Solo empieza con Folio delante o al tocar su aviso: tras
  reiniciar o actualizar queda ese aviso
  ([restricciones](https://developer.android.com/develop/background-work/services/fgs/restrictions-bg-start#wiu-restrictions)). Si Android lo cierra, vuelve al abrir Folio.
- **De quién es el micrófono:** las reuniones, el dictado y la ventana de Quill lo piden con `Oye.hold`, y él lo suelta y vuelve solo. Con una llamada u otra aplicación
  grabando, Android le da silencio ([micrófono compartido](https://developer.android.com/media/platform/sharing-audio-input)); el aviso lo dice.
- **Al oírla** abre `AssistActivity` y le da lo dicho desde la frase (`Tail`, cuatro segundos en memoria y lo que siga), que va por el tubo de `Voice`. Lo que quede de la frase
  lo quita `after_phrase`. Si el reconocedor no admite el sonido de Folio, la ventana escucha de nuevo y **esa orden hay que repetirla**. Si nadie dice nada en unos
  segundos, se cierra en silencio. Con el teléfono bloqueado, lo mismo que con el botón, y enciende la pantalla.
- **Antes de enviar algo a la nube, se enseña lo oído y se pregunta** (dueño, 2026-12-28; `Assistant.sends`): si la ventana la abrió la frase, lo que el teléfono no hace él solo
  y contesta un proveedor en la nube (`QuillNow.local`) no se envía ni se escribe en la libreta hasta un «sí», dicho o pulsado. Lo mismo con «busca en internet…», que abre
  Google. Con «no», o a los ocho segundos sin respuesta, se cierra en silencio y lo oído se olvida; si contestan otra cosa se pregunta una vez más, y a la segunda se cierra. Tras el
  «sí», o si alguien toca el micrófono o el teclado, no se vuelve a preguntar en esa ventana. Un modelo del teléfono contesta sin preguntar, pero antes de buscar en internet pide permiso aunque
  esté permitido (`QuillChat::ask_heard`). Abierta con el botón, nada cambia.
- **Batería, calculada y no medida:** en silencio solo se mide el volumen, pero el teléfono no puede dormirse. Con los valores de ejemplo de Android (3 mA dormido, 50 mA
  más despierto; [tabla](https://source.android.com/docs/core/power/values)) son hasta 1.200 mAh al día, una cuarta parte de una batería de 5.000 mAh. Un teléfono de hoy
  debería gastar menos: hay que medirlo.
- **APK:** sherpa-onnx ya iba para los hablantes y su biblioteca trae ya el detector de frases (mirado en la de arm64): no añade ninguna.
- **Play Protect:** no nombra ninguno de los permisos nuevos; el manifiesto fusionado no tiene ninguno de los que mira `tools/ci/android-signed.sh`.
- `VoiceInteractionService` solo sustituye al reconocedor del teléfono en Android 10 y 11; desde 12 sería la vía para escuchar tras reiniciar sin tocar nada.
- **Probado** en el ordenador: el bucle con un micrófono de mentira (`OyeTest`), la ficha (`Pictures.assistant_oye`), la ventana (`Pictures.assistant`) y la pregunta antes de
  enviar (`Pictures.assistant_unsure`, `quill_web.rs`).

## Mejoras pedidas (dueño, 2026-12-29, tras usarlo; sin empezar)

- **En qué libretas mira:** a elegir, como en los widgets, entre la última abierta y todas. Preguntó a qué hora era su primera clase y contestó que no había nada: estaba en
  otra libreta. Hoy el ordenador solo mira la abierta (`Pill::notebook`). Cambia, para el asistente, lo decidido el 2026-12-10 («Quill no cruza datos entre libretas»): decir de qué
  libreta sale cada cosa y respetar en cada una sus permisos y sus proveedores aceptados. Una con contraseña y cerrada no se puede leer: decirlo, en vez de «no he encontrado nada».
- **Que solo conteste a su dueño:** aprender su voz al encender «Oye Quill» y no abrirse con la de otros. Ya hay huellas de voz para las reuniones (`crates/meeting/src/voices.rs`);
  falta medir si bastan con una frase tan corta. Sería comodidad, no seguridad: una grabación puede engañarla.
- **Escuchar sin el aviso fijo en Android:** mirar cómo lo hacen otros asistentes y qué permite Android a uno que no viene con el teléfono, con la documentación oficial. Hoy el aviso es
  el del servicio en primer plano (`OyeService`).
- **Se cierra con demasiada facilidad:**
  - Android: cualquier toque fuera de la píldora la cierra (`ui/Assistant.kt`, el fondo entero), también el que se da para que no se apague la pantalla; y si se apaga, `onStop`
    la cierra. Nada mantiene la pantalla encendida mientras Quill escucha, piensa o contesta.
  - Ordenador: se cierra en cuanto otra ventana tiene el foco (`view.rs`, `observe_window_activation`), aunque esté pensando o contestando.
- **Windows, fallo a la vista:** alrededor de la píldora se ve el rectángulo de su ventana, más claro que lo de detrás y con sombra en los bordes. Tendría que ser transparente.
