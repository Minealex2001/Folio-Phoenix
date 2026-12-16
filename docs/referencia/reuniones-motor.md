# Reuniones: estudio del motor (captura, Whisper, diarización, worker)

Fecha: 2026-12-10. Base: prototipo `crates/audio` (ver `ESTADO.md`, `results_*.jsonl`), app antigua (`FolioApp/lib/meeting_worker`, `whisper_service.dart`) y `docs/referencia/reuniones.md`. Lo medido viene del prototipo; lo marcado **sin verificar** sale de conocimiento general o no se pudo comprobar (no se hizo búsqueda web ni se capturó audio en este estudio).

## 1. Captura en Windows 11

- **Elección: `cpal` 0.18 (Apache-2.0)**, ya probado: mic (Yeti GX: 48 kHz, 1 canal, F32) llega; un dispositivo de salida abierto como entrada da loopback WASAPI (`build_input_stream` sobre `default_output_config`). Alternativas: crate `wasapi` (más control: eventos, process loopback; **sin verificar** versión/licencia) o `windows` 0.62 directo (máximo control, más `unsafe` y COM). Recomendación: cpal en la fase 1; pasar a `windows`/`wasapi` solo si se necesita captura por proceso.
- **Quirk del loopback (medido)**: el loopback abre pero WASAPI no entrega buffers mientras no suena nada (0 callbacks). El prototipo lo trata como silencio con reloj de pared (`capture.rs`, mezclador sincroniza al carril vivo más lento). Pendiente: sondeo con audio real. Alternativa conocida (**sin verificar**): reproducir un stream de silencio en el mismo endpoint para forzar buffers; evita huecos de reloj.
- **Captura por proceso (process loopback)**: `ActivateAudioInterfaceAsync` con `VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK` (incluir/excluir árbol de un PID) existe desde Windows 10 build 20348 / Windows 11; en este equipo (build 26300) debería estar disponible (**sin probar**). Útil para «solo Teams/Zoom» y para excluir la propia Folio. No lo expone cpal; exigiría `windows` crate. Dejar para fase posterior.
- **Permiso de micrófono**: Ajustes > Privacidad > Micrófono (global y «apps de escritorio»). Si está denegado, WASAPI abre el endpoint pero entrega silencio/ceros o falla con `E_ACCESSDENIED` según versión (**sin verificar el modo exacto**). Detección práctica: tras abrir, si RMS == 0 exacto durante 1-2 s y el dispositivo no es virtual, emitir `no_mic_permission`; además leer la clave de registro `HKCU\...\CapabilityAccessManager\ConsentStore\microphone` (**sin verificar**) y enlazar a `ms-settings:privacy-microphone`. El loopback no requiere permiso de micrófono.
- **Remuestreo y mezcla (hecho)**: resampler propio sinc ventaneado a 16 kHz mono, mezcla de carriles, ring SPSC (`dsp.rs`, 24 tests). Para diarización por canal conviene **conservar mic y sistema como dos pistas separadas** además de la mezcla.
- Responsividad medida: 7 hilos de inferencia en CPU retrasan un hilo de 16 ms hasta 26-60 ms; con 4 hilos 3,5 ms; con GPU 1,1 ms.

## 2. Whisper local

| Opción | Licencia | Estado / nota |
|---|---|---|
| `whisper-rs` 0.16.0 + `whisper-rs-sys` 0.15.0 (whisper.cpp) | Unlicense (crates, verificado en `~/.cargo/registry`); whisper.cpp/ggml MIT (LICENSE en el sys-crate) | **Elegido**; medido. Build con CMake + libclang (bindgen) |
| `candle` (Hugging Face) | MIT/Apache-2.0 (**sin verificar**) | Whisper en Rust puro; GPU solo CUDA/Metal, sin Vulkan; más lento en CPU que ggml (**sin verificar**) |
| CTranslate2 / faster-whisper | MIT (**sin verificar**) | Rápido en CUDA, sin Vulkan; bindings Rust inmaduros; C++ pesado |
| `sherpa-onnx` (k2-fsa) | Apache-2.0 (**sin verificar**) | Ofrece Whisper ONNX + VAD + diarización en un solo runtime; bindings Rust comunitarios; más lento que ggml para Whisper |
| Ejecutar `whisper-cli.exe` (como la app antigua, v1.7.6) | MIT | Sin compilar, pero sin streaming ni parciales; descarga de binario |

**GPU backends**: Vulkan es el único neutral (NVIDIA/AMD/Intel) y ya está medido en RTX 5080 (feature `gpu-vulkan`). CUDA (`whisper-rs/cuda`) solo NVIDIA y exige toolkit de ~3 GB para compilar y redistribuir DLLs; no hay nvcc aquí. DirectML: whisper.cpp no lo soporta (solo lo usa ONNX Runtime para el VAD, ver abajo). Metal en macOS: automático, sin probar.

**Medido (streaming tiempo real, 144 s sintéticos, TTS)**: CPU Ryzen 7 9700X: base 4,1 % WER es / 1,1 s; small-q5_1 2,8 % / 1,0 % en, latencia 2,7-2,9 s; medium y large-v3-turbo en CPU no viables (rtf 1,28 y 1,8). Vulkan RTX 5080: **large-v3-turbo 1,9 % es / 1,3 % en, latencia 0,62 s, 1,1 GB RSS, carga 1,7 s**; small 0,57 s (primera carga 6,4 s por shaders). Streaming con VAD y contexto supera al troceado fijo (small-q5_1: 2,8 % vs 3,7 % a 30 s; 10 s fijo es peor: 6,9 % / 15,7 %). Solo con TTS sintético y una máquina potente: sin verificar con voz real, ruido de sala ni GPUs integradas.

**VAD**: Silero v5 vía `voice_activity_detector` 0.2.1 (MIT; modelo Silero MIT) sobre `ort` 2.0.0-rc.10 (MIT/Apache-2.0). Problema: `ort-sys` arrastra DirectML.dll y falla sin crear carpetas `target\release\build\{examples,deps}`. Pendiente decidir VAD en Rust puro (`earshot`, **sin verificar**) para quitar `ort`.

## 3. Toolchain de ESTA máquina (comprobado sin instalar nada)

| Herramienta | Estado |
|---|---|
| Rust | rustc/cargo 1.100.1 (`~\.cargo\bin`); whisper-rs-sys exige >= 1.88 |
| MSVC | VS 2026 (v18) Community y BuildTools; toolset 14.52.37025. `cl`/`link` no están en PATH global (hace falta entorno VS/`x.ps1`) |
| CMake | 4.4.4 (WinGet Links) |
| Ninja | no en PATH (no hace falta con el generador de VS) |
| clang/LLVM | no en PATH; `libclang.dll` solo vía paquete Python `clang` (ruta fijada en `env.ps1` como `LIBCLANG_PATH`) |
| Vulkan SDK | `C:\VulkanSDK\1.4.363.0` (glslc en PATH); solo para compilar |
| CUDA | no instalado (sin nvcc, sin carpeta NVIDIA GPU Computing Toolkit) |
| Perl / NASM | `%LOCALAPPDATA%\folio-build-tools\perl` y `\nasm\nasm-3.02` (también carpeta `dl`) |
| GPU | NVIDIA GeForce RTX 5080, driver 32.0.16.2147 (más un «Sunshine Virtual Display Driver») |
| Runtime del sistema | `vulkan-1.dll` y `DirectML.dll` en System32 |

Notas de build (del prototipo): `env.ps1` fuerza `/O2` (el crate `cmake` lo quita y whisper.cpp va ~10x más lento: **sin eso los números no valen**) y AVX2/FMA/F16C, `GGML_NATIVE=OFF`. Vulkan: usar target dir corto (`E:\fvk`) por MAX_PATH. La máquina del usuario final no necesita SDK: solo `vulkan-1.dll` del driver. Cualquier PC sin AVX2 fallaría con ese binario (**sin verificar** si se necesita variante de reserva).

## 4. Diarización

~~El propietario decidió: sin perfiles de voz persistentes entre reuniones.~~ **Cambiado el 2026-12-16**: el dueño
aprobó «Voces conocidas» (maqueta `crates/ui/mockup/reuniones/voces/`). Las etiquetas siguen siendo por reunión
(«Hablante N»), pero Folio guarda, **dentro de cada libreta y cifrada con ella**, la huella de las voces que el usuario
nombra y la usa para poner el nombre en las reuniones siguientes de esa libreta (o preguntar «¿Es …?»). Dónde se
guarda, umbrales y límites: `docs/PLAN_MIGRACION.md`, sección «Voces conocidas».

1. **Atribución por canal (fase 1, coste casi nulo)**: segmento procedente de la pista mic = «Tú»; pista sistema = «Otros». Se decide por energía relativa de cada pista durante el segmento (con eco/altavoces, el mic recoge el sistema: aplicar umbral y preferir sistema si su energía es dominante; usar cascos lo evita). Precisión: muy alta cuando se usan cascos; **sin medir** con altavoces.
2. **Varios interlocutores remotos («Otros» → Speaker 1..N)** requiere diarización real sobre la pista sistema:
   - `sherpa-onnx` offline speaker diarization: pyannote-segmentation-3.0 (MIT, **sin verificar**; el repositorio pyannote exige aceptar condiciones en Hugging Face, la conversión ONNX de k2-fsa es redistribuible, **sin verificar**) + embedding 3D-Speaker / NeMo / WeSpeaker (licencias Apache-2.0/CC-BY-4.0 según modelo, **sin verificar**) + clustering. Es offline por lotes, no en vivo.
   - Embeddings propios con `ort` + clustering aglomerativo por reunión: más trabajo; DER típico 10-20 % en reunión real (**sin verificar**, cifra de literatura general).
   - `tinydiarize` en whisper.cpp: requiere modelos `-tdrz` solo en inglés (**sin verificar**) y no hay variante multilingüe; descartado.
   - Heurística de la app antigua (silencios, salto acústico, dominancia mic/sistema): reutilizable como respaldo.
3. Expectativa: la diarización cambia etiquetas, no el texto; permitir «Renombrar» y «Fusionar hablante» (ya en `reuniones.md` R1). Ejecutarla **al detener** como paso de postproceso, no en vivo.

## 5. Proceso worker separado

**Por qué**: un fallo de whisper.cpp/ggml/driver Vulkan (abort en C++, pérdida de dispositivo) no debe tumbar Folio; el audio no se pierde si el worker graba a disco. La app antigua ya lo hace (`--meeting-worker`, NDJSON sobre TCP local, ping/shutdown). Contrapartida: el prototipo es in-process y mide bien; el worker añade IPC y ~1 GB extra de RSS aislados.

**Protocolo** (comparado):
- **stdio NDJSON**: lo más simple, sin puertos ni firewall, muere junto con la tubería; sin reconexión si Folio reinicia. Recomendado para comandos y eventos.
- Named pipe (`\\.\pipe\folio-meeting-<pid>`): permite reconexión de una Folio nueva a un worker vivo; ACL por usuario; algo más de código (tokio/`windows`). Opción si se quiere «worker sobrevive a propósito».
- TCP localhost (lo que usa la app antigua): cualquier proceso local puede conectar sin token; evitarlo salvo con puerto efímero + token.
- Mantener un `version` en el mensaje `hello` y `ping/pong` cada 2 s.

**Grabación que sobrevive al crash**:
- El worker **posee y escribe** los ficheros; Folio solo lee. Directorio por sesión: `<datos usuario>/meetings/<uuid>/` con `mic.wav`, `system.wav` (PCM i16 16 kHz mono, cabecera WAV con tamaño provisional) y `journal.ndjson`.
- Escritura **append-only** de segmentos de ~15 s (`seg-000123.wav`) más journal con una línea por evento: `started`, `segment_written {n, t0, t1, bytes}`, `transcribed {n}`, `stopped`. `fsync` por segmento; el journal es la verdad.
- Recuperación al arrancar Folio: buscar sesiones sin `stopped`; reparar cabecera WAV (recalcular tamaños por longitud del fichero), re-encolar los segmentos sin `transcribed` y ofrecer «Recuperar reunión». Solo cabe una sesión activa (como la app antigua).
- Los ficheros viven fuera de la libreta cifrada mientras se graba; al completarse, Folio los importa a `attachments/` (cifrado) y borra el temporal. Al bloquear la libreta: detener y cerrar (la app antigua guarda a los 12 s).
- **Ciclo de vida**: Windows **Job Object** con `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` para que el worker muera con Folio (`windows` crate); para sobrevivir a propósito, lanzar con `CREATE_BREAKAWAY_FROM_JOB`/sin job y reconectar por named pipe. Recomendación inicial: muere con Folio, pero primero cierra y finaliza el WAV al detectar EOF de stdin (apagado limpio) y el journal cubre un kill brusco. Watchdog en Folio: sin pong 6 s → matar y reiniciar el worker retomando la sesión (nuevo segmento).
- Mismo ejecutable con `--meeting-worker` (como la app antigua) o binario aparte `folio-meeting-worker.exe`; esto último aísla las DLL de Vulkan/ort y facilita actualizar.

## 6. Descarga y almacenamiento de modelos

- Origen: `https://huggingface.co/ggerganov/whisper.cpp/resolve/main/<fichero>` (como la app antigua). Tamaños de la app antigua: tiny 75 MB, base-q8_0 78 MB, small-q8_0 252 MB, medium-q8_0 785 MB, large-v3-turbo-q8_0 834 MB. El prototipo midió con modelos **sin cuantizar o q5_1** (small, small-q5_1, large-v3-turbo, medium); **q8_0 no está medido en WER/latencia**: medir antes de fijarlo.
- Licencia de pesos: OpenAI Whisper MIT (los ggml son conversiones; **sin verificar** la ficha del repositorio HF). Silero VAD: MIT.
- Integridad: la app antigua solo valida el estado HTTP; **añadir SHA-256** fijado en el código (por modelo, tomado de la ficha HF «Files» / `x-linked-etag`, **sin verificar**) y comprobar tras la descarga.
- Descarga: fichero `.part` + `Range:` para reanudar (**HF soporta Range**, sin verificar), verificar `Content-Length`, renombrar atómicamente tras el hash, reintentos con espera 1/2/4 s, progreso en bytes. Comprobar espacio libre (`GetDiskFreeSpaceExW`) >= tamaño x 1,2 antes de empezar → error `disk_low`; la grabación necesita también ~115 MB/h por pista (i16 16 kHz) → comprobar al iniciar y avisar.
- Ubicación: dir de datos por usuario, p. ej. `%LOCALAPPDATA%\Folio\models\` (el prototipo usa `%LOCALAPPDATA%\FolioDev\models` en desarrollo), **fuera de la libreta cifrada** (son públicos, grandes y compartibles entre libretas). Conservar solo el modelo activo (como antes).
- Descarga ejecutada por la app (UI y progreso) o por el worker en el paso `setup`; recomiendo el worker emita `progress` pero con la lógica de descarga en un módulo común.
- Selección automática por hardware: prototipo sugiere GPU Vulkan → large-v3-turbo; CPU → small-q5_1 (tiempo real aceptable) o base; medium/turbo en CPU no válidos. La regla de la app antigua (por RAM/CPU) ya no sirve: decidir por **GPU detectada + prueba de calentamiento** (rtf < 0,7 o bajar de modelo).

## 7. Plan por fases y riesgos

| Fase | Contenido | Esfuerzo (1 desarrollador) |
|---|---|---|
| 0 | Cerrar pendientes del prototipo: loopback con audio real, VRAM real, q8_0, VAD sin `ort`, voz humana real | 2-3 días |
| 1 | Worker `folio-meeting-worker` (stdio NDJSON, job object, watchdog) + trait `MeetingEngine` + grabación append-only + journal + recuperación | 6-8 días |
| 2 | Descarga de modelos (resume, SHA-256, disco), detección GPU/CPU y selección de modelo, errores tipados | 3-4 días |
| 3 | Atribución Tú/Otros por canal, UI de estados, métricas | 3 días |
| 4 | Diarización de varios remotos (sherpa-onnx o ort) al detener | 5-8 días |
| 5 | Process loopback por app, macOS (ScreenCaptureKit + Metal), Linux (PipeWire) | 2-3 semanas, sin estimar con rigor |

**Riesgos (ordenados)**
1. Rendimiento en equipos sin GPU decente: solo small/base viables; la calidad cae (4 % WER es en TTS, real peor). Medir en un portátil sin dGPU.
2. Loopback sin buffers en silencio y eco mic/sistema sin cascos: afecta a sincronía y a «Tú» vs «Otros».
3. Compilación frágil: CMake/MSVC `/O2`, MAX_PATH con Vulkan, `ort-sys` con DirectML, libclang desde un paquete de Python; necesita script reproducible y CI.
4. Crash de ggml/Vulkan por drivers: mitigado por el worker, pero requiere reintento con CPU automático (ya cae a CPU si la GPU no inicia).
5. Permisos de micrófono mal detectados (silencio, no error).
6. Diarización multi-hablante sin medir, licencias de modelos sin verificar.
7. Descarga de HF: cambios de URL/hashes, red inestable.
8. Resultados medidos con voz sintética; sin audio real de reuniones.

**Contrato del worker con `MeetingEngine`** (la app define el trait; el worker debe emitir, NDJSON con `type` y `seq`):
- `hello {version, backend, model}` y `ready`.
- `progress {step: download_model|load_model|warmup|recording|diarizing|finalizing, done, total}`.
- `level {source: mic|system, rms, peak, t_s}` (~10 Hz).
- `speech_start {t_s}`; `partial {segment, text, start_s, end_s}`; `final {segment, text, start_s, end_s, speaker: "you"|"spk_N", source, lang, confidence?}` (el prototipo ya produce Started/Level/SpeechStart/Partial/Final/Stats/Error/Stopped; faltan speaker y progress).
- `stats {backend: vulkan|cpu|metal, device?, rtf, queue_s}`; `heartbeat`.
- `error {kind, message, fatal}` con `kind`: `no_mic_permission`, `system_audio_unavailable`, `model_download_failed`, `disk_low`, `no_gpu` (aviso no fatal, sigue en CPU), `model_load_failed`, `worker_crashed` (lo emite el host), `unexpected`.
- `stopped {transcript_path, audio_paths, duration_s}`.
- Comandos: `start {mic, loopback, lang, model, gpu, dir}`, `stop`, `cancel`, `marker {kind,t_s}` (opcional), `ping`, `shutdown`, `recover {dir}`.

## Ventana flotante: lo que ofrece GPUI 0.3.0 y lo que falta

Verificado leyendo el código de gpui (y probado: se abre y se cierra en la app).
- `WindowKind::PopUp` en Windows crea la ventana con `WS_EX_TOPMOST | WS_EX_TOOLWINDOW`: siempre encima y sin botón en la barra de tareas. No se puede cambiar lo de "encima" con la ventana abierta; por eso el ajuste "Siempre encima" se aplica la próxima vez que se abre (si está apagado se usa `Normal`).
- `focus: false` se traduce en `SW_SHOWNOACTIVATE`: abrirla no le quita el foco a Folio ni a la otra aplicación.
- Arrastre con `WindowControlArea::Drag` y plegado a píldora con `window.resize` (320x214 a 214x40).
- Pérdida de foco: `observe_window_activation` / `is_window_active`. Al activarse la propia ventana flotante la principal también se desactiva, así que antes de abrirla se comprueba que ninguna ventana de Folio esté activa.
- Falta: atajos globales (de todo el sistema); la ventana flotante no puede recibirlos, y el atajo de marcador solo funciona con Folio en primer plano. Falta también cambiar "encima" en caliente y ocultarla del Alt+Tab de forma independiente.
