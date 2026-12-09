# folio-audio: estado (prototipo, fuera del workspace principal)

## Hecho
- Crate aislado (`[workspace]` propio, target propio). Captura WASAPI (mic + loopback, cpal 0.18), remuestreo propio (sinc ventaneada), mezcla, ring SPSC, VAD Silero v5 (crate `voice_activity_detector`, ONNX Runtime) + segmentador con histéresis, máx. 20 s, solape 0,6 s, prompt con texto previo, parciales en vivo, finales con marcas de tiempo.
- Motor whisper-rs 0.16 (whisper.cpp) en hilo dedicado, modelo cargado una vez, calentamiento al cargar, aborta parciales si llega un final.
- API: `Session::start(cfg) -> (Session, Receiver<Event>)`, `session.stop() -> Transcript`. Eventos: Started, Level, SpeechStart, Partial, Final, Stats (incluye `backend`), Error, Stopped.
- Ejemplos: `transcribe` (--devices, --probe, --file, --live), `bench` (una fila JSON por proceso). 24 tests unitarios pasan (remuestreo, mezcla, segmentador, WER, solape).
- GPU: feature `gpu-vulkan` (compilada y probada en RTX 5080), `gpu-metal` automática en macOS (SIN PROBAR). Si la GPU no inicia, cae a CPU y `Stats.backend` lo dice (probado con FOLIO_GPU_DEVICE=9).
- Captura en vivo: mic Yeti GX llega (48 kHz, 1 canal, F32, RMS 0,0024); el loopback abre, pero WASAPI no entrega buffers si no suena nada (0 callbacks). El mezclador lo trata como silencio y sigue con reloj de pared.

## Resultados (streaming en tiempo real, es/en sintéticos ~144 s, TTS de Windows)
CPU (Ryzen 7 9700X, 7 hilos), WER es / en, latencia p50 desde fin de habla:
| modelo | WER es | WER en | lat p50 | pico RSS | carga |
|---|---|---|---|---|---|
| base | 4,1% | n/d (jfk 4,5%) | 1,1 s | 430 MB | 0,13 s |
| small-q5_1 | 2,8% | 1,0% | 2,7-2,9 s | 580 MB | 0,17 s |
| small | 3,4% | 1,3% | 2,5-5,0 s | 860 MB | 0,4-0,9 s |
| medium (clip 33 s es) | 0% | - | 10 s (rtf 1,28, se atrasa) | 2,0 GB | 7,9 s |
| large-v3-turbo (clip 33 s es) | 0% | - | 21 s (rtf 1,8, inutilizable) | 2,0 GB | 12 s |

Vulkan (RTX 5080, `--gpu`):
| modelo | WER es | WER en | lat p50 | pico RSS | carga |
|---|---|---|---|---|---|
| small | 3,4% | pendiente | 0,57 s | 610 MB | 6,4 s (1ª vez, shaders) |
| large-v3-turbo | 1,9% | 1,3% | 0,62-0,63 s | 1,1 GB | 1,7 s |
| medium | no medido (cancelado) | - | - | - | - |

Troceado fijo (small-q5_1, sin VAD ni contexto): 30 s -> 3,7% es / 2,9% en; 10 s -> 6,9% es / 15,7% en. Streaming con VAD: 2,8% / 1,0%. Con ruido (SNR 10 dB) streaming small-q5_1 5,3% es / 1,6% en vs 30 s fijo 5,9% / 3,9%.
Dos voces (es, small-q5_1): 2,5%. jfk.wav: 0% (small), 4,5% (base: "ask not" -> "as not").
Responsividad (hilo de 16 ms): en reposo máx. 0,6-1 ms; con 7 hilos de inferencia CPU hasta 26-60 ms de retraso; con 4 hilos 3,5 ms; con GPU 1,1-1,2 ms.
Todo está en `results_cpu.jsonl`, `results_cpu2.jsonl`, `results_gpu.jsonl`.

## Compilar
CPU (PowerShell):
```
Set-Location E:\Repositories\Folio\Octavo\crates\audio
. .\env.ps1
..\..\x.ps1 build --release --examples
..\..\x.ps1 test --release
```
Antes de la 1ª compilación crear (bug de ort-sys al copiar DirectML.dll): `target\release\build\examples`, `target\release\build\deps`, `target\release\examples`, `target\release\deps`.
`env.ps1` fuerza `/O2` en CMake: el crate `cmake` lo quita en MSVC y whisper.cpp iba ~10 veces más lento. Sin eso los números no valen.

Vulkan (necesita Vulkan SDK 1.4.363 en C:\VulkanSDK, solo para compilar):
```
. .\env.ps1
$t = 'E:\fvk'
New-Item -ItemType Directory -Force $t\release\build\examples,$t\release\build\deps,$t\release\examples,$t\release\deps
$env:CARGO_TARGET_DIR = $t
..\..\x.ps1 build --release --examples --features gpu-vulkan
```
Se usa `E:\fvk` (ruta corta) porque con `crates\audio\target-vk` el sub-proyecto `vulkan-shaders-gen` falla por MAX_PATH (FileTracker FTK1011 y "No CMAKE_C_COMPILER could be found").
Ejecutar: `E:\fvk\release\examples\bench.exe --gpu ...` o `transcribe.exe`. DLLs del binario: solo `vulkan-1.dll` del sistema (nada del SDK), más DirectML.dll (de ONNX Runtime, existe en System32 de Windows 11) y VCRUNTIME140.

## Pendiente (lista recortada)
- Vulkan: small en, medium en, ruido y dos voces con large-v3-turbo (a velocidad 3), 1 comprobación de VRAM real (hoy solo se mide RSS).
- Sondeo del loopback con audio real (sin hacer ruido no entrega buffers).
- Decidir VAD sin DirectML (p. ej. `earshot`, Rust puro) para no depender de DirectML.dll ni de ort.
- Nombre del dispositivo GPU en `Stats.backend` (hoy solo "vulkan"; el log de ggml con el nombre no se captura).

## Problemas conocidos
- Hilos de inferencia vs UI: 7 hilos en CPU dan retrasos de hasta 26-60 ms en un hilo de 16 ms. Usar 4 hilos o GPU; en la app, bajar la prioridad de los hilos.
- MAX_PATH al compilar Vulkan en rutas largas (ver arriba).
- `ort-sys` rc.10 falla si no existen `target\release\build\examples|deps`.
- Latencia de los finales en CPU con small: 2,5-5 s porque el codificador siempre procesa 30 s; con GPU baja a ~0,6 s (incluye 0,48 s de silencio de cierre).
- Latencias de las filas a velocidad 3 no son representativas.
- Metal/CoreML: no probado.
