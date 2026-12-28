# Quill como asistente del teléfono: segunda versión (2026-12-28)

`index.html`. El dueño validó los sonidos, el tamaño de la píldora y el de la respuesta (2026-12-28). El resto lo dio por bueno el mismo día («prográmalo»). El contrato, en `docs/ASISTENTE.md`. Pidió que ocupe menos, un aire más a Gemini sin perder a Folio, que hable, otros sonidos y que busque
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
- **Quill, más vivo** (dueño: «dale más animaciones»): doce gestos (pestaña «Quill»), hechos con muelles, de modo que cada uno enlaza con el anterior. No se corta
  en el borde de la píldora y responde si se le toca. En Android se hace en `Mascot.kt`, con los mismos números (`REST` y `POSE`).
- **Saca cosas** (dueño: «si enciende la linterna, que saque una linterna»): cada acción tiene su objeto y su movimiento (`PROPS`, dieciocho): linterna que alumbra,
  teléfono que suena, despertador, temporizador, campana tachada, altavoz, cascos, avión de papel, calendario, tarea, libro (sus notas), mapa, paraguas, gafas de sol,
  cámara, lápiz y candado. Una orden nueva en `orders.rs` lleva el suyo. Con «Reducir movimiento», el objeto sale quieto.
- **Buscar solo lo justo** (dueño: «no sé si es necesario que lea páginas»). Por orden, y se para en cuanto lo sabe:
  1. Folio o el teléfono: órdenes, cuentas, calendario, tareas, tiempo, notas.
  2. Lo que el modelo ya sabe y no cambia. Al pie, «Sin buscar» o quién contesta.
  3. Lo que se buscó hace poco: se guarda un rato, con su hora, y un sitio elegido se recuerda.
  4. **Una búsqueda**, contestando con lo que devuelve, sin abrir nada. Aquí se quedan horarios, resultados, precios y definiciones.
  5. Abrir páginas, solo si la búsqueda no lo dice, se contradice, o se pide comparar, resumir o detalle. Se dice cuántas.
  - Hoy `web_tool_rules` (`folio-quill`) no dice cuándo leer: hay que añadirlo, y sirve también para el ordenador.
  - Con la clave de Gemini, los sitios se podrían pedir a Google Maps, que da horarios (<https://aistudio.google.com/docs/maps-grounding>). La documentación solo
    promete inglés y obliga a citar «Google Maps»: probarlo en español antes de decidir. El Nominatim público de OpenStreetMap, descartado: una petición por
    segundo entre todos los usuarios (<https://operations.osmfoundation.org/policies/nominatim/>).
- **Mensajes** (dueño, 2026-12-28; pestaña «Mensajes»). Dos maneras, en Ajustes: **al decir «sí»** (de serie) o **«Lo pulso yo»**.
  - Siempre se ve antes a quién, por dónde y qué. La primera vez pregunta por dónde, y lo recuerda por persona: no vuelve a salir (dueño, 2026-12-28); se cambia en la memoria de Quill. Se corrige hablando.
  - Con «sí», un SMS sale; WhatsApp y Telegram se abren con el texto puesto y falta el último toque.
  - Hoy (`Hands.write`): abre la aplicación de SMS, o WhatsApp si se nombra, con el texto puesto.
  - WhatsApp y Telegram solo dejan eso a otra aplicación: abrir el chat con el texto escrito (<https://faq.whatsapp.com/5913398998672934>,
    <https://core.telegram.org/api/links>). Pulsar «enviar» por el usuario pediría accesibilidad, y contestar, leer los avisos: Play Protect bloquea la APK con
    cualquiera de los dos. La plataforma de empresas de WhatsApp no es para cuentas personales. Nada de clientes no oficiales.
  - Un SMS sí se puede enviar solo, con `SEND_SMS` (no está en la lista de Play Protect; comprobarlo con una APK de verdad). Siempre enseñando antes el texto.
  - Más adelante, `AppFunctions` (Android 16+): deja que un asistente use funciones de otras aplicaciones, pero hoy solo los del sistema
    (<https://developer.android.com/ai/appfunctions>). La Comisión Europea obliga a Google a abrir once funciones de Android a otros asistentes, desde julio de 2027
    (<https://ec.europa.eu/commission/presscorner/detail/en/ip_26_1634>). Dependerá también de que cada aplicación publique las suyas.
- **En el PC** (dueño, 2026-12-28: «como funcionaba Cortana en Windows 10, como funciona Siri en macOS»; pestaña «En el PC»): la misma píldora sobre cualquier programa.
  - Se abre con un atajo de cualquier aplicación (`global_keys.rs`; propuesto Ctrl + Alt + Espacio, que se podrá cambiar) o desde el icono de la bandeja. Abajo en
    Windows y Linux; arriba a la derecha en macOS. Se habla o se escribe sin tocar nada antes; Esc la cierra. Folio tiene que estar en marcha (bandeja).
  - Hace: abrir programas, volumen, música, temporizador, buscar notas y archivos, resumir lo copiado (solo si se pide), tareas, eventos, internet y mensajes.
    Apagar o reiniciar pregunta siempre.
  - Ya están los gestos de base (`folio_ui::mascot`), el dictado con Whisper (`quill/dictation.rs`), la web y los permisos. Falta: la ventana, los objetos, los
    sonidos, la voz del sistema, `orders.rs` en un crate común y las órdenes del ordenador, en los tres sistemas.
  - Por comprobar: en Wayland una aplicación no elige dónde sale su ventana; el volumen y la búsqueda de archivos de cada sistema.
  - «Oye Quill» (dueño, 2026-12-28): opcional, apagado de serie, en el teléfono y en el ordenador.
- **Dónde está el usuario** (dueño: «necesitaremos saber temas como la ubicación»), solo cuando la pregunta lo pide:
  - De serie, la ciudad de «El tiempo», que Folio ya guarda; sin permiso de Android. Sin ciudad, se pregunta antes de buscar.
  - «Donde esté»: solo la ubicación aproximada (`ACCESS_COARSE_LOCATION`, unos 3 km²,
    <https://developer.android.com/develop/sensors-and-location/location/permissions>), solo con la ventana abierta, nunca en segundo plano. La ciudad sale de la
    lista de `crates/weather`, en el teléfono: a la búsqueda va el nombre de la ciudad, **nunca las coordenadas**, y no se guardan.
  - Si hay varios sitios, pregunta cuál y lo recuerda (memoria de Quill, que se ve y se borra). «Cómo llegar» abre los mapas.
  - Un horario se contesta solo si lo dice la búsqueda (o la página, si hubo que abrirla), con el enlace al lado. Si no está claro, lo dice.
  - Por comprobar al hacerlo: que Play Protect no bloquee la APK por el permiso nuevo.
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
