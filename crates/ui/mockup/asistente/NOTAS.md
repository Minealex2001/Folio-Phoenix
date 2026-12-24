# Quill como asistente del teléfono: notas de la maqueta (2026-12-24)

**Aprobada por el dueño, 2026-12-24, con lo del teléfono, y hecha** (`docs/FOLIO_MOVIL.md`, «Asistente del teléfono»). Pidió que no obligue a elegir entre Quill y el asistente de Google: también tiene que manejar el teléfono. Pedido por el dueño: mantener pulsado el botón del asistente, que salga una ventanita de Quill, pase la voz a texto y conteste.

- **Se puede.** Una aplicación puede ser el asistente digital de Android con un `VoiceInteractionService` o atendiendo `ACTION_ASSIST`
  (<https://source.android.com/docs/core/permissions/android-roles>), y su ventana sale encima de lo que haya
  (<https://developer.android.com/reference/android/service/voice/VoiceInteractionSession>).
- **Samsung:** el botón lateral abre el «asistente digital» que se elija; su ayuda lo explica con Perplexity
  (<https://www.samsung.com/us/support/answer/ANS10010357/>). Con Folio, sin probar.
- **Elegirlo** es cosa del usuario, en los ajustes de Android.
- **Voz a texto** en el teléfono (`SpeechRecognizer` sin conexión, API 31, o el Whisper de Reuniones). El audio no se guarda.
- **Gemini Nano** solo contesta: las tareas y los eventos dictados los tiene que entender Folio (`dateparse`), o un modelo con la clave del usuario.
- **Bloqueado:** se puede apuntar, pero nada de las notas se enseña hasta desbloquear. Una libreta con contraseña pide además la huella.
- **«Hey Quill»** (que escuche siempre) no se propone: no consta que Android lo permita a una aplicación normal.

## Lo del teléfono (añadido el 2026-12-24)

Lo entiende Folio sin modelo, con órdenes conocidas en español e inglés; así va al momento y sin internet. Por comprobar en la documentación al hacerlo.

- **Directo:** linterna, volumen, música, alarma y temporizador, abrir una aplicación, ir a un sitio, buscar en la web.
- **Con un permiso de Android:** silencio y «no molestar», llamar (contactos y teléfono; se confirma siempre), el calendario del teléfono.
- **A medias:** un mensaje se deja escrito y lo envía la persona.
- **No:** Wi-Fi y Bluetooth (se abre su panel), la casa conectada.
- **Lo que no sabe:** buscar en Google o pasar la pregunta a Gemini.
