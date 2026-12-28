# Quill como asistente del teléfono: segunda versión (2026-12-28)

`index.html`, **pendiente de que la valide el dueño**. Pidió que ocupe menos, un aire más a Gemini sin perder a Folio, que hable, otros sonidos y que busque
en internet con la IA. Sustituye el aspecto de la primera (`v1.html`, notas más abajo); lo que hace con el teléfono sigue valiendo. Sin programar.

- **Una barra que está siempre y un cuerpo que a veces no:** escuchando, pensando o al hacer algo, solo la píldora (66 dp). Para contestar crece hasta media
  pantalla; se arrastra hacia arriba para verla entera y hacia abajo para cerrarla.
- **Resplandor** en el borde de abajo, con el color de acento: sigue la voz, corre al pensar y late al hablar. Con «Reducir movimiento», quieto.
- **Habla** si se le habla y calla si se le escribe. Marca por dónde va leyendo; tocando se calla. Con la voz del teléfono (decidido por el dueño, 2026-12-28); una de
  Quill Cloud, quizá después.
- **Conversación:** al terminar de hablar vuelve a escuchar, con la respuesta a la vista.
- **Sonidos propios:** escucho, hecho y error, de dos notas, y vibración. Quitar el pitido de Android hay que probarlo en un teléfono: no hay opción
  documentada; desde Android 13 se le puede dar el audio al reconocedor (`EXTRA_AUDIO_SOURCE`,
  <https://developer.android.com/reference/android/speech/RecognizerIntent>), pero no todos lo admiten.
- **Internet:** pregunta la primera vez que hace falta (decidido por el dueño, 2026-12-28) y dice con qué busca. La búsqueda básica no sirve para noticias ni horarios.
- **Lo que sale del teléfono** se sigue diciendo al pie de cada respuesta. Bloqueado, nada de las notas.
- **Fuera de momento:** «Hey Quill» y leer lo que hay en la pantalla.

Los datos son inventados. La voz y los sonidos de la maqueta los pone el navegador: en el teléfono la voz será la suya.

---

# Primera versión (`v1.html`, 2026-12-24)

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
