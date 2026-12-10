# Notas de reunión

Fuente: FEATURES.md §20 (l. 605-660), §50 (2309-2333). Código: `meeting_note_block_widget.dart`, `meeting_note_*dialog.dart`, `meeting_note_live_assist_panel.dart`, `lib\services\meeting_note_*.dart`, `whisper_service.dart`, `transcription_hardware_*.dart`, `audio_mixer_service.dart`, `system_audio_service.dart`, `diarization_service.dart`, `lib\meeting_worker\`, `settings_page_section_meeting_note.dart`.

## R1. Bloque `meeting_note`: grabación y estados

- **Qué hace**: graba micrófono y audio del sistema, transcribe (local con Whisper o en la nube con Quill Cloud) y separa hablantes («Speaker N»). Solo transcripción y diarización: sin análisis de emociones ni biometría (nivel de riesgo «limitado», EU AI Act).
- **Opciones y valores por defecto** (por bloque salvo indicación)
  - Interruptor «Generar transcripción» (defecto activado; si se desactiva se guarda solo el audio).
  - Motor: «Local (Whisper)» / «Quill Cloud» (solo si Quill está activo y `canUseCloudAi`; coste «1 Tinta por cada 5 min. grabados»).
  - Tipo de reunión (solo con Quill): General; 1 a 1; Seguimiento; Planificación; Cliente/Comercial.
  - Idioma de transcripción: Automático, es, en, pt, fr, it, de; por defecto el del app si está en la lista, si no automático.
  - Botones en reposo: «Preparar reunión» / «Regenerar preparación», «Generar checklist», «Editar preparación», «Insertar en página», «Iniciar grabación».
  - Estados: reposo → preparación (descarga de binario/modelo) → grabando («Grabando mm:ss», «Detener», transcripción en vivo, indicador de audio del sistema) → procesando en la nube («Segmentos procesados n/m», ETA, «Cancelar subida») → completada.
  - Completada: resumen (narrativa, puntos clave, acciones con «Crear tarea»), «Generar/Regenerar resumen», marcadores (Importante, Decisión, Acción, Pregunta, Nota), métricas, transcripción con «Renombrar hablante» y «Fusionar hablante», «Refinar hablantes con IA», «Copiar transcripción», «Regenerar transcripción», «Enviar a Quill…», «Reintentar transcripción en la nube», «Transcribir» (posterior), «Nueva grabación», páginas relacionadas.
- **Dónde aparece**: en la página; menú contextual del bloque para la transcripción posterior.
- **Reglas y casos límite**
  - Solo escritorio (Windows WASAPI, macOS ScreenCaptureKit, Linux PipeWire); en otras plataformas «Solo disponible en escritorio.». Solo una sesión activa a la vez.
  - Captura en un proceso aparte (`--meeting-worker`, NDJSON sobre TCP local) con reserva en proceso; audio PCM Int16 16 kHz mono; trozos WAV de ~15 s; ventanas de energía de 250 ms para diarización. Los trozos se procesan en serie.
  - No hay duración máxima de grabación (solo un tope de 8 min para el procesado en la nube; sondeo cada 3 s hasta 4 min por trozo; 3 intentos con espera 1/2/4 s). Tinta: máx(1, techo(segundos/300)), cobrada una vez con el primer trozo. Reservas: «Tinta insuficiente. Cambiando a Whisper local.» o «Cloud no disponible. Usando Whisper local.»; los trozos sin enviar permiten «Reintentar».
  - **No hay aviso de consentimiento de grabación**; el único diálogo es la autorización de IA en la nube («¿Usar IA en la nube para Live Assist?»).
  - Qué se guarda: audio WAV conservado en `attachments/meeting_<fecha>_<uuid>.wav` (ruta en `url`); transcripción como texto `Speaker N: …` en `text` (no hay JSON aparte); campos `meetingNote*` (provider, título, idioma, canal, marcadores, preparación, métricas, resumen, auto-asistencia); bloque marcado `aiGenerated`.
  - Al bloquear la libreta se guarda la grabación activa (12 s) y se cancelan las transcripciones posteriores.
- **Dependencias**: micrófono y audio del sistema; Whisper (binario `whisper.cpp` v1.7.6 descargado de GitHub y modelos de HuggingFace); Folio Cloud para el motor en la nube.
- **Fuente**: §20; código.
- **En la reescritura**: F5 completa; solo existe la sonda (plan §2). El plan afirma «Estados del bloque: reposo, preparación, grabando, procesando en la nube, completada»: coincide.

## R2. Modelos de transcripción y ajustes

- **Opciones y valores por defecto** (globales; Ajustes > Quill > «Nota de reunión (audio)», solo escritorio)

| Modelo | Fichero | MB | Etiqueta |
|---|---|---|---|
| tiny | ggml-tiny | 75 | «Rápido» |
| **base (defecto)** | ggml-base-q8_0 | 78 | «Equilibrado» |
| small | ggml-small-q8_0 | 252 | «Preciso» |
| medium | ggml-medium-q8_0 | 785 | «Avanzado» |
| turbo | ggml-large-v3-turbo-q8_0 | 834 | «Máxima calidad» |

  FEATURES.md solo cita `tiny` y `base-q8_0`. Ajustes: «Elegir modelo automáticamente según el hardware» (`meetingNoteAutoWhisperModel`, false), «Forzar transcripción local (puede ir lento o inestable)» (false; solo visible si el hardware no es viable), «Micrófono» (vacío = predeterminado del sistema, con «Actualizar lista»), «Salida del sistema (loopback)» (vacío = predeterminado), «Modelo de transcripción» (desactivado con el modo automático). Pie: «Procesamiento 100% local en tu dispositivo.»
- **Reglas y casos límite**: regla del modelo automático (RAM redondeada a GiB par): RAM <8 GiB o CPU <4 → tiny; RAM ≥32 y CPU ≥12 → turbo; RAM ≥20 y CPU ≥10 → medium; RAM desconocida: CPU ≥12 medium, ≥8 small, si no base; RAM ≥16 y CPU ≥8 → small; si no base. Local es viable con CPU ≥2 y RAM desconocida o ≥3 GiB. Solo se conserva el `.bin` del modelo activo.
- **Dependencias**: hardware (sonda por PowerShell en Windows).
- **Fuente**: §20 l. 625-638; código.
- **En la reescritura**: «Perfil de hardware», «Whisper local» F5; el plan fija GPU `large-v3-turbo` por defecto y `small` en CPU: **decisión distinta** de la app antigua (base).

## R3. Asistente en vivo, preparación y disparo inteligente

- **Qué hace**: durante la grabación sugiere preguntas o puntos; prepara agenda y checklist; propone resúmenes.
- **Opciones y valores por defecto**: panel plegable con botón «Sugerir» (único disparador; sin sondeo automático): envía los últimos ~1.500 caracteres y devuelve como máximo 3 sugerencias de ≤15 palabras. Interruptor «Auto-asistencia (MCP)» (`meetingNoteAutoAssistEnabled`): al pulsar «Sugerir» ejecuta además una pasada con herramientas limitadas a `meeting_get_context`, `meeting_create_bookmark`, `meeting_generate_checklist` (2 pasos, panel «Resultados MCP»). Aviso de turno largo (≥3 min sin interrupción, separación mínima 2 min, descartable). Resumen: secciones Summary / Key Points / Action Items (máx. 8 cada una); las acciones solo se convierten en bloques `task` con clic. Sugerencia proactiva al terminar (snackbar de 8 s «extraer action items»; `proactiveSuggestionsEnabled` true).
- **Dónde aparece**: dentro del bloque en grabación.
- **Reglas y casos límite**: el «disparo inteligente por calendario» de FEATURES.md no se corresponde con un calendario externo (no existe integración de calendario): ver diferencias. Primera vez por sesión: diálogo de uso de IA en la nube si el proveedor es Quill Cloud.
- **Dependencias**: Quill activado (proveedor local o nube).
- **Fuente**: §50 l. 2309-2333; código.
- **En la reescritura**: «Asistente en vivo», «Preparación previa y disparo inteligente» F5.

## R4. Marcadores, métricas y transcripción posterior

- **Qué hace**: marcadores en la línea de tiempo (tipos Importante, Decisión, Acción, Pregunta, Nota); métricas por cálculo local (palabras/min, preguntas = número de `?`, monólogo más largo, palabras por hablante; sin análisis de sentimiento); transcripción sobre audio existente.
- **Opciones y valores por defecto**: marcador desde el botón «Añadir marcador» de la barra de reunión activa (tipo `important`, snackbar «Marcador añadido»). **El atajo global `Ctrl+Shift+B` (ajuste habilitado por defecto) no está implementado.** Transcripción posterior: diálogo con motor, idioma (mismos 7) y «Coste estimado: n Tinta»; la ejecuta `PostHocTranscriptionJobManager` en segundo plano.
- **Dónde aparece**: bloque y barra de reunión.
- **Reglas y casos límite**: diarización local: marcadores tinydiarize si el modelo los emite o, si no, turnos por silencio, salto acústico y dominancia mic/sistema; perfiles de hablante persisten entre trozos, número ilimitado.
- **Dependencias**: ninguna.
- **Fuente**: §20, §50.
- **En la reescritura**: «Marcadores y métricas», «Transcripción posterior» F5.

## R5. Barra de reunión activa e historial global

- **Qué hace**: la sesión continúa al cambiar de página; una barra en el pie del sidebar la muestra mientras hay grabación o procesado. Historial global: lista todas las páginas con al menos un `meeting_note`.
- **Opciones y valores por defecto**: barra: «Reunión en curso», «Grabando mm:ss» (o «Preparando…», «Deteniendo…», «Procesando con Quill Cloud…»), botones «Añadir marcador», «Ir a la reunión», «Detener»/«Cancelar subida». Historial («Historial de reuniones»): único filtro, búsqueda «Buscar reuniones» por título y vista previa de transcripción; sin fecha real de modificación (orden inverso de la lista); estado vacío «Todavía no hay notas de reunión.».
- **Dónde aparece**: barra: pie del sidebar (siempre visible solo mientras dura); historial: botón de la barra superior.
- **Reglas y casos límite**: el bloque `meeting_note` es solo escritorio.
- **Dependencias**: ninguna.
- **Fuente**: §20 l. 647-660, §50.
- **En la reescritura**: «Sesión en segundo plano y barra activa», «Historial global de reuniones» F5; sitio fijo en la barra de pestañas según plan F2 (**el código lo pone en el pie del sidebar**).
