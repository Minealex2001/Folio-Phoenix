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
- Pruebas (debug): `FOLIO_ASSIST_FAKE=<fichero>` no abre, apaga ni envía nada y apunta ahí lo que habría hecho; `FOLIO_ASSIST_HEAR=<fichero>`, lo que «oye», una línea
  cada vez; `FOLIO_ASSIST_CLEAR=1`, como si hubiera compositor.

## Estado

- **Núcleo** (`folio_quill::{orders, reach, web_turn, web_need}`, `folio_weather::nearest`, exportado en `folio-mobile`): hecho y probado con proveedores y un buscador
  de mentira; sin probar con un buscador ni con Gemini Nano de verdad.
- **Ordenador**: hecho y visto en Linux (X11, Xvfb con y sin compositor), con órdenes, voz y proveedor de mentira. Windows y macOS, solo compila. Sin probar: micrófono,
  voz y WhatsApp de verdad, y Wayland con un compositor. La ciudad es la de «El tiempo».

### «Oye Quill»: medido (2026-12-28), sin enlazar a ningún ajuste

Motor en `folio_meeting::wake` (tres ficheros, 26,5 MB; en el ordenador, dentro del trabajador de reuniones, protocolo 10). Cifras, modelo y licencia en
`crates/meeting/eval/2026-12-28/oye-quill.md`. Con voces sintéticas que no se usaron para ajustarlo: 66 % sola, 90 % con una orden detrás; 0,7 falsos avisos por
hora de lectura en español. No llega al 85 % puesto como mínimo: decide el dueño. Windows, macOS y Android, sin compilar.

Android, investigado y sin probar en un teléfono: servicio en primer plano de tipo `microphone`, encendido con Folio a la vista y con «Parar» en su notificación.
- No arranca solo tras reiniciar (14+): lo enciende una notificación que se toca
  ([restricciones](https://developer.android.com/develop/background-work/services/fgs/restrictions-bg-start)).
- Abrir la ventana desde el fondo pide `SYSTEM_ALERT_WINDOW`, que el papel de asistente concede desde Android 12
  ([documentación](https://developer.android.com/guide/components/activities/background-starts)); en 10 y 11 hay que pedirlo.
- El punto del micrófono se ve siempre (12+). En una llamada, o si otra aplicación visible graba, se oye silencio
  ([micrófono compartido](https://developer.android.com/media/platform/sharing-audio-input)); en Android 9, no ofrecerlo.
- `VoiceInteractionService` solo sustituye al reconocedor del teléfono en Android 10 y 11; desde 12 sería la vía para escuchar tras reiniciar sin tocar nada.
