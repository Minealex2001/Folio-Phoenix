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
siete» solo cuando las dos mitades son órdenes; si no, una sola. `folio-mobile` los exporta con los mismos nombres.

`reply(said) -> Reply { Yes, No, Text { text }, By { via }, Other }`: lo que se dice ante un borrador, en los seis idiomas. La duda nunca es un sí.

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
(Ctrl+Alt+Espacio, apagado como los demás hasta que se encienda aquí o en Ajustes) y la entrada «Preguntar a Quill» de la bandeja. Pregunta con el mismo
`QuillHub` que Folio, con sus permisos; con la libreta bloqueada hace lo que no la necesita. Se cierra con Esc y al pasar a otra ventana.

## Estado

- **Núcleo** (`folio_quill::{orders, reach, web_turn, web_need}`, `folio_weather::nearest`, exportado en `folio-mobile`): hecho y probado con proveedores y un buscador
  de mentira; sin probar con un buscador ni con Gemini Nano de verdad.
- **Ordenador**: la tarjeta de internet y «Cómo escribo a cada persona» (memoria de Quill), hechas y vistas en Linux (Xvfb). La ciudad es la de «El tiempo».
  Lo demás del ordenador, sin hacer.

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
