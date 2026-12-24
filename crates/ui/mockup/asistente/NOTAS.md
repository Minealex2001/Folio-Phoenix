# Quill como asistente del teléfono: notas de la maqueta (2026-12-24)

**Pendiente de aprobar.** Pedido por el dueño: mantener pulsado el botón del asistente, que salga una ventanita de Quill, pase la voz a texto y conteste.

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
