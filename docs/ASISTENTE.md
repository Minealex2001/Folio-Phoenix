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

- **Libretas** (dueño, 2026-12-29: «como los widgets»): «La última abierta» o «Todas» (de serie), en el ordenador y en Android. Solo el asistente: el chat de Folio sigue en la
  libreta abierta.
- **No se cierra solo mientras tenga algo que leer o que contestar** (dueño, 2026-12-29).

## Piezas

### `folio_quill::wide`: preguntar a todas las libretas

- `retrieve` y `read` hacen en cada una lo de siempre y lo juntan; `Source.notebook` dice de cuál es cada cosa cuando no es la abierta. Los puntos de dos libretas no se
  pueden comparar: manda cuántas palabras de la pregunta tiene cada pasaje y, a igualdad, su puesto en su libreta. En las demás se busca por palabras, sin vectores.
- Solo se leen las que no tienen contraseña y dejan que lo suyo vaya a quien contesta. Las demás salen bajo la respuesta con su porqué (`Why`), y «Permitir» da ese permiso
  en ellas y vuelve a preguntar. Una con contraseña no se lee nunca desde otra, ni abierta: lo que dice acabaría en la conversación de una que no la tiene.
- Lo que se escribe, y la conversación, va siempre a la abierta. En el ordenador, `quill/others.rs`; en el teléfono, `QuillChat::wide`.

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
`QuillHub` que Folio, con sus permisos; con la libreta bloqueada hace lo que no la necesita. Se cierra con Esc, con su ✕
y con el atajo; con el teclado en otra ventana, solo si lleva 8 s sin nada que leer ni que contestar (`Pill::idle`).

- **Es un añadido:** el chat de Folio no cambia. La píldora pregunta en una conversación propia (`QuillHub::apart`); «Abrir en Folio» la pone en pantalla. Si se
  cierra mientras contesta, la respuesta sigue por detrás, como las demás.
- `brain.rs` decide (sin ventana ni sistema, con sus pruebas), `view.rs` lo hace y `view/draw.rs` lo pinta. Lo del ordenador va por `hands.rs`.
- **Quill cabe siempre en su caja** (`rig::BOX`): con algo en la mano se dibuja más pequeño. Un gesto o una cosa nueva entra en `Pose::ALL` o `Prop::ALL` y lo mide
  `all_of_him_is_always_inside_his_box`; para verlos, `FOLIO_RIG_SHEET=<png> cargo test -p folio-ui rig_sheet -- --ignored`.
- **Los clics de fuera de la píldora pasan** al programa de debajo: forma de entrada en X11, `set_input_region` en Wayland, ventana transparente al ratón según dónde esté
  el puntero en Windows (`WS_EX_TRANSPARENT`) y macOS (`ignoresMouseEvents`).
- **En Windows** la ventana se queda sin marco, sombra ni fondo teñido (`place::{untinted, bare}`): gpui la hace con marco y se veía alrededor.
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

Motor en `folio_meeting::wake` (tres ficheros, 26,5 MB; en el ordenador, dentro del trabajador de reuniones, protocolo 12). Cifras, modelo y licencia en
`crates/meeting/eval/2026-12-28/oye-quill.md`. Con voces sintéticas que no se usaron para ajustarlo: 66 % sola, 90 % con una orden detrás; 0,7 falsos avisos por
hora de lectura en español. No llega al 85 % puesto como mínimo; el dueño, con las cifras
delante, lo quiere como un ajuste normal, apagado de serie.

**En el ordenador** (2026-12-28; `assist/ear.rs`, fila en `assist/settings.rs`): Ajustes › Quill › «En el ordenador» › «Oye Quill», apagado de serie y solo de ese
ordenador; también en el menú de la bandeja. Necesita la píldora encendida.

- **Micrófono propio** (dueño, 2026-12-29): se elige ahí mismo y no es el de Reuniones; vale para «Oye Quill» y para lo que se dicta en la píldora. De serie, el del sistema. El
  dictado del chat de Folio sigue con el de Reuniones.
- **«Solo mi voz»** (dueño, 2026-12-29; `assist/ear/voice.rs`, cifras en `crates/meeting/eval/2026-12-29/voz.md`): al encenderlo ofrece aprender la voz (la frase 5 veces) y después no contesta a
  cualquiera. Con voces sintéticas, el dueño casi nunca se queda fuera y pasan entre 5 y 11 de cada 100 veces que lo dice otra persona; con mucho ruido (menos de unos 14 dB) no decide y se abre
  con cualquiera. **Es comodidad, no seguridad**: una grabación también lo abre. Se guardan solo números, en el llavero de ese equipo (`assist/voice`), nunca audio; no se sincronizan ni van al
  registro. «Olvidar» los borra. Si el llavero no los devuelve, contesta a cualquiera y la fila lo dice.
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
  Con «no», o con 8 s sin respuesta, se cierra en silencio y lo oído se olvida; si alguien sigue hablando de otra cosa, vuelve a preguntar una vez y a la segunda se cierra. **El sí se
  recuerda y no se pregunta más** (dueño, 2026-12-29; `Likes::oye_sends`, por equipo); se vuelve a pedir con «Pedir permiso para enviar». Un proveedor nuevo pide el suyo, como siempre. Si faltaba el permiso del proveedor, sale solo esa tarjeta. Tocar el micrófono o teclear también vale como que hay alguien: ya no pregunta. Mientras alguien habla, los 8 s no corren.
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
- **Sin aviso fijo desde Android 12** (2026-12-29, `QuillService`, un `VoiceInteractionService`): al asistente elegido lo mantiene en marcha el propio Android y le presta el permiso
  de usar el micrófono desde detrás ([cómo se une a él](https://android.googlesource.com/platform/frameworks/base/+/refs/heads/android16-release/services/voiceinteraction/java/com/android/server/voiceinteraction/VoiceInteractionManagerServiceImpl.java)),
  así que no hace falta servicio en primer plano ni su aviso, y empieza solo al encender el teléfono. El punto verde del micrófono se ve siempre. Quien ya tenía elegido a Folio
  reinicia el teléfono una vez tras actualizar (Android solo mira el papel al cambiarlo o al arrancar); mientras tanto, y en Android 10 y 11, sigue `OyeService`.
  En esos dos no se hace: el servicio obliga a declarar un reconocedor y Android lo pondría como el del teléfono.
- **`OyeService`**, servicio en primer plano de tipo `microphone` con un aviso callado y «Parar». Android no deja quitarlo desde la aplicación; en la ficha, «Ocultar» abre los
  ajustes de ese aviso. Solo empieza con Folio delante o al tocar su aviso
  ([restricciones](https://developer.android.com/develop/background-work/services/fgs/restrictions-bg-start#wiu-restrictions)).
- **Lo que Android no permite:** que la frase la oiga el chip de bajo consumo (`MANAGE_HOTWORD_DETECTION`, `CAPTURE_AUDIO_HOTWORD`: solo aplicaciones que vienen con el teléfono,
  [manifiesto](https://android.googlesource.com/platform/frameworks/base/+/refs/heads/android16-release/core/res/AndroidManifest.xml)). Por eso escucha el procesador, y el punto no se apaga.
- **Solo mi voz** (`Learning`, `Lesson`): al encenderlo se dice «Oye Quill» unas veces; se puede saltar, repetir y olvidar. Es comodidad, no protección.
- **No se cierra sin querer** (`Assistant.outside`, `lit`, `sleep`): con algo en marcha o por leer hacen falta dos toques fuera en dos segundos; recién abierta, ninguno cuenta. La
  pantalla sigue encendida mientras escucha, piensa o contesta, y un rato para leer. Si se apaga sola, la ventana espera hasta diez minutos y, bloqueado, no enseña lo de las notas.
  Atrás, deslizar hacia abajo y la «×» cierran siempre; otra aplicación delante, también.
- **De quién es el micrófono:** las reuniones, el dictado y la ventana de Quill lo piden con `Oye.hold`, y él lo suelta y vuelve solo. Con una llamada u otra aplicación
  grabando, Android le da silencio ([micrófono compartido](https://developer.android.com/media/platform/sharing-audio-input)); el aviso lo dice.
- **Al oírla** abre `AssistActivity` y le da lo dicho desde la frase (`Tail`, cuatro segundos en memoria y lo que siga), que va por el tubo de `Voice`. Lo que quede de la frase
  lo quita `after_phrase`. Si el reconocedor no admite el sonido de Folio, la ventana escucha de nuevo y **esa orden hay que repetirla**. Si nadie dice nada en unos
  segundos, se cierra en silencio. Con el teléfono bloqueado, lo mismo que con el botón, y enciende la pantalla.
- **Antes de enviar algo a la nube, se enseña lo oído y se pregunta** (dueño, 2026-12-28; `Assistant.sends`): si la ventana la abrió la frase, lo que el teléfono no hace él solo
  y contesta un proveedor en la nube (`QuillNow.local`) no se envía ni se escribe en la libreta hasta un «sí», dicho o pulsado. Lo mismo con «busca en internet…», que abre
  Google. Con «no», o a los ocho segundos sin respuesta, se cierra en silencio y lo oído se olvida; si contestan otra cosa se pregunta una vez más, y a la segunda se cierra. El
  «sí» **se recuerda** (dueño, 2026-12-29; `Likes.oyeSends`; «Pedir permiso para enviar» en la ficha). Si alguien toca el micrófono o el teclado, no se pregunta en esa ventana. Un modelo del teléfono contesta sin preguntar, pero antes de buscar en internet pide permiso aunque
  esté permitido (`QuillChat::ask_heard`). Abierta con el botón, nada cambia.
- **Batería, calculada y no medida:** en silencio solo se mide el volumen, pero el teléfono no puede dormirse. Con los valores de ejemplo de Android (3 mA dormido, 50 mA
  más despierto; [tabla](https://source.android.com/docs/core/power/values)) son hasta 1.200 mAh al día, una cuarta parte de una batería de 5.000 mAh. Un teléfono de hoy
  debería gastar menos: hay que medirlo.
- **APK:** sherpa-onnx ya iba para los hablantes y su biblioteca trae ya el detector de frases (mirado en la de arm64): no añade ninguna.
- **Play Protect:** no nombra ninguno de los permisos nuevos; el manifiesto fusionado no tiene ninguno de los que mira `tools/ci/android-signed.sh`.
- **Probado** en el ordenador: el bucle con un micrófono de mentira (`OyeTest`), la ficha (`Pictures.assistant_oye`), la ventana (`Pictures.assistant`) y la pregunta antes de
  enviar (`Pictures.assistant_unsure`, `quill_web.rs`), los toques y la pantalla (`assistant_stays`), la voz (`assistant_voice`) y las libretas (`assistant_books`).

## Mejoras pedidas (dueño, 2026-12-29, tras usarlo): hechas

- **En qué libretas mira:** «La última abierta» o «Todas» (de serie), en el ordenador y en Android. Cada fuente dice de qué libreta es y, al pulsarla, la abre por esa página. Las que no se
  han podido mirar (con contraseña, o que no dejan usar ese proveedor) se nombran, con «Permitir» en las segundas. Ordenador: visto en Linux con el modelo de mentira.
- **Que solo conteste a su dueño:** «Solo mi voz», arriba. Falta probarlo con personas.
- **Se cerraba con demasiada facilidad:** arriba, «Cerrar». Ordenador: visto en Linux.
- **Windows, el rectángulo alrededor de la píldora:** la ventana ya no lleva marco, sombra, redondeo ni fondo del sistema (`place.rs`, `bare` y `untinted`). Solo compila: falta verlo.
- **Micrófono propio:** no es el de Reuniones.
- **Android, sin aviso permanente:** desde Android 12, si Folio es el asistente elegido (`QuillService.kt`). Falta verlo en un teléfono.
