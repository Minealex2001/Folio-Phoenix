# Investigación: diarización de la pista del sistema (reuniones)

Fecha: 2026-12-10. Rama `meet-diar`. Prototipo: `crates/meeting/examples/diar.rs`, detrás de la feature
`diar-spike` (la compilación normal no descarga ni enlaza nada nuevo).

## Recomendación

Hacerlo **solo al detener** (paso «Hablantes» que ya existe), con **sherpa-onnx 2.0.4** (crate oficial de
Rust) + **pyannote segmentation 3.0** + **CAM++ VoxCeleb (3D-Speaker)**, umbral 0.7 y una fusión de
grupos pequeños. Dos condiciones para que se vea bien:

1. **Partir las líneas por los cambios de hablante.** El VAD de energía de Folio cierra un enunciado tras
   600 ms de silencio, así que junta turnos de personas distintas: aun con diarización perfecta, solo
   ~80 % del tiempo de habla queda con la etiqueta correcta si se pone una etiqueta por línea.
2. **Limitar la memoria en reuniones largas** (crece con la duración, ver abajo): ventana con más salto o
   procesar por bloques.

Estimación: **6–8 días** (ver «Encaje»). En vivo no hay nada fiable: la aproximación medida da 42 % de DER.

## Candidatos

| Candidato | Código | Modelos | Windows x64 | Notas |
|---|---|---|---|---|
| **sherpa-onnx** (k2-fsa) | Apache-2.0; crate `sherpa-onnx` 2.0.4 publicado el 2026-12-09, repo activo (16,5k estrellas) | ver tabla de modelos | Sí: binarios oficiales `win-x64-shared-MT-Release` (8,7 MB comprimido) | ONNX Runtime 1.28.2 **solo CPU** dentro (no lleva DirectML.dll). GPU en Windows solo con la variante CUDA (490–600 MB, solo NVIDIA): no merece la pena. No choca con el VAD actual (Rust puro, sin ORT). |
| pyannote community-1 (vía `speakrs`, Rust) | crate sin licencia visible en el README | CC-BY-4.0, **descarga con condiciones en Hugging Face** | CLI x64 CPU/CUDA | Mejor clustering (VBx); DER publicado por el autor, no verificado. `ort` 2.0 en pre-release. |
| `pyannote-rs` (thewh1teagle) | MIT | seg-3.0 + WeSpeaker | Sí (ort) | Pipeline simplificado; un tercero informa resultados muy malos. Descartado. |
| NVIDIA Streaming Sortformer | — | v2 CC-BY-4.0; v2.1 NVIDIA Open Model License | ONNX de terceros | **Máximo 4 hablantes**: no sirve para 7. |
| tinydiarize (whisper.cpp) | — | solo inglés | — | Descartado (ya estaba en `reuniones-motor.md`). |

### Modelos (licencia y tamaño)

| Fichero | Tamaño | Licencia | Fuente |
|---|---|---|---|
| `sherpa-onnx-pyannote-segmentation-3-0` (`model.onnx` / `model.int8.onnx`) | 5,7 MB / 1,5 MB (archivo 7,0 MB) | MIT (fichero LICENSE del archivo, «Copyright (c) 2022 CNRS») | release `speaker-segmentation-models` de k2-fsa; original `pyannote/segmentation-3.0` en HF es MIT pero **con condiciones de acceso**; la conversión de k2-fsa se descarga sin ellas |
| `3dspeaker_speech_campplus_sv_en_voxceleb_16k.onnx` (**elegido**) | 29,6 MB | Apache-2.0 (API de ModelScope, `iic/speech_campplus_sv_en_voxceleb_16k`) | release `speaker-recongition-models` de k2-fsa |
| `3dspeaker_speech_eres2net_base_sv_zh-cn_3dspeaker_16k.onnx` | 39,6 MB | Apache-2.0 (ModelScope) | ídem |
| `wespeaker_en_voxceleb_resnet34_LM.onnx` | 26,5 MB | CC-BY-4.0 (docs de WeSpeaker: los modelos VoxCeleb siguen la licencia del dataset) → exige atribución | ídem |
| `nemo_en_titanet_small.onnx` | 40,3 MB | CC-BY-4.0 según la ficha de TitaNet **Large**; la de Small no la encontré | ídem |
| `sherpa-onnx-reverb-diarization-v1` | 9,1 MB | **No comercial** | no usar |

Coste para el usuario: ~31 MB de modelos (descarga) + ~23,7 MB de DLL (`sherpa-onnx-c-api.dll` 5,9 MB +
`onnxruntime.dll` 17,8 MB) junto al worker.

Fuentes: https://github.com/k2-fsa/sherpa-onnx (licencia, releases v2.0.4),
https://crates.io/crates/sherpa-onnx, https://k2-fsa.github.io/sherpa/onnx/speaker-diarization/models.html,
https://huggingface.co/pyannote/segmentation-3.0, https://huggingface.co/pyannote/speaker-diarization-community-1,
https://modelscope.cn/models/iic/speech_campplus_sv_en_voxceleb_16k,
https://github.com/wenet-e2e/wespeaker/blob/master/docs/pretrained.md,
https://huggingface.co/nvidia/speakerverification_en_titanet_large,
https://huggingface.co/nvidia/diar_streaming_sortformer_4spk-v2, https://docs.rs/crate/speakrs/latest.

## Cómo se midió

- Voces: Windows solo tiene **4 voces distintas** (OneCore Helena, Laura, Pablo en español; SAPI Zira en
  inglés; Helena de SAPI es la misma voz). Se añadieron 4 voces de **Kokoro** (Apache-2.0, release
  oficial de k2-fsa, generadas con el propio sherpa-onnx; en inglés porque Kokoro en sherpa no trae
  español). Total 8.
- Conversaciones con verdad conocida: 2, 4 y 7 hablantes; 3 y 30 min; turnos log-uniformes de 1,5 a 30 s,
  15 % interjecciones de una palabra (la mitad dentro del turno de otro), 15 % de solapes de 0,3–1,5 s,
  pausas de 0,2–1 s, ganancia ±4 dB por voz, ruido de fondo. Casos «difíciles»: 2 y 4 voces femeninas.
  Variante «llamada»: Opus 16 kb/s modo VoIP a 48 kHz y vuelta a 16 kHz.
- Métricas: DER por tramas de 10 ms (con y sin collar de 0,25 s, solapes incluidos, asignación óptima);
  acierto por turno; y **lo que vería la app**: los enunciados que corta el VAD de Folio sobre esa pista,
  cada uno con la etiqueta de mayor solape (`utt`), y cuántos abarcan dos hablantes (≥0,5 s cada uno).
- PC del dueño, CPU, 8 hilos, release. Memoria = pico del conjunto de trabajo del proceso.

**Las voces TTS son más fáciles que una llamada real** (timbres muy separados, sin ruido, sin eco, sin
voces que cambian de micro): las cifras sintéticas son un techo, no lo esperable.

## Resultados sintéticos

3 min, umbral por defecto 0,5 (las 4 redes de embeddings dan casi lo mismo; CAM++ elegida por licencia,
tamaño y velocidad):

| Caso | Hablantes hallados | DER sin collar | Tiempo | Memoria |
|---|---|---|---|---|
| 2 voces | 2/2 | 0,8 % (0,0 % con collar) | 9–25 s (RTF 0,05–0,12) | ~210 MB |
| 2 voces femeninas, Opus | 2/2 | 5,7 % | | |
| 4 voces, limpio / Opus | 4/4 | 0,8 % / 0,6 % | | |
| 4 femeninas, Opus | 7 (umbral 0,7: **4**) | 15,7 % (umbral 0,7: **5,7 %**) | | |
| 7 voces, limpio / Opus | 8 (umbral 0,7: 6) | 11,9 % / 7,5 % (0,7: 8,0 %) | | |

30 min, 7 voces, CAM++:

| Variante | Hallados | DER | Interjecciones bien | Turnos con solape bien | `utt` | Tiempo | Memoria |
|---|---|---|---|---|---|---|---|
| limpio, 0,5 | 11 | 5,1 % | 30 % | 70 % | 81,7 % | 88 s | 609 MB |
| Opus, 0,5 | 17 | 6,2 % | 40 % | 68 % | 81,8 % | 108 s | 653 MB |
| Opus, 0,7 | 10 | 4,2 % | 40 % | 70 % | 83,0 % | 104 s | 593 MB |
| **Opus, 0,7 + fusión (<20 s)** | **7** | **3,5 %** | 50 % | 70 % | 83,6 % | 86 s (+fusión) | 593 MB |
| Opus, 0,7, salto de ventana 0,5 | 8 | 8,7 % | 20 % | 67 % | 82,0 % | **17 s** | 528 MB |
| **En vivo** (embedding por enunciado + clustering en línea) | 6 | **41,6 %** | 30 % | 35 % | 61,8 % | 7 s | 402 MB |
| 4 voces, Opus, 0,7 | 4/4 | 3,0 % | 67 % | 76 % | 83,5 % | 102 s | 567 MB |

- Las interjecciones (<1,5 s) se atribuyen mal (20–50 %): pyannote descarta tramos cortos y los
  embeddings de 1 s no son fiables.
- **De 131–136 enunciados del VAD, 51–57 (≈40 %) abarcan dos hablantes**: por eso `utt` se queda en
  ~82 % aunque el DER sea 3–5 %. Partir por los cambios de hablante subiría lo visible a ≈ 100 − DER.

## Audio real (vídeo indicado por el dueño)

Solo un fragmento de **3,5 min** de la parte central (la pista completa se borró al recortarlo; el
fragmento también se borró al terminar). Sin verdad de referencia; no se escuchó ni se transcribió nada.

- Hablantes: 3 voces con >30 s cada una y una cuarta con 11–19 s; el resto son grupos de pocos segundos.
  Grupos hallados: umbral 0,5 → 12; 0,6 → 11; 0,7 → 7; 0,8 → 6; número fijo 7 → 7; 0,6 + fusión de
  grupos <10 s → **4**. No pude comprobar de oído cuántas voces distintas hay.
- 53–58 tramos de diarización, de ellos 16–22 de menos de 1,5 s; 9 s de solape sobre 192 s de habla (5 %).
- **12 de 27 enunciados del VAD (77 % del tiempo de habla) abarcan dos hablantes**: en una llamada real
  los turnos se pisan o se suceden sin 600 ms de silencio, mucho más que en el sintético (≈40 %).
- 9,5–10,5 s y ~220 MB para los 3,5 min (RTF ≈ 0,05).
- Antes de que el dueño pidiera usar solo un fragmento se habían hecho 6 pasadas de la pista entera
  (~43 min); solo dejo dos cifras técnicas: con umbral 0,5 salen ~90 grupos (el umbral por defecto no
  vale para audio real) y el **pico de memoria fue de 1,1 a 2,0 GB**.

Conclusión: el audio real es claramente más difícil: sobresegmenta mucho más (el umbral tiene que subir a
~0,7 y hace falta la fusión) y los enunciados mezclados pasan del 40 % al 77 % del tiempo.

## Memoria y duración

3 min ≈ 210 MB; 30 min ≈ 600 MB; 43 min reales 1,1–2,0 GB (crece más que lineal: el clustering trabaja
con todos los embeddings de ventana a la vez). **Extrapolación** (no medida) para 1 h: 1,5–3 GB y 3–4
min de CPU. Con salto de ventana 0,5 el tiempo baja 5× (17 s para 30 min) pero el DER sube a 8,7 % y la
memoria apenas baja (528 MB). Para reuniones largas: diarizar por bloques de ~20 min y unir los grupos
por similitud de centroides (lo mismo que hace la fusión), o subir el salto solo por encima de cierta
duración. Sin medir.

## Encaje en Folio

- **Dónde:** en el worker, en `Session::finish` (`crates/meeting/src/session.rs`), dentro del paso
  `Step::Speakers` que ya emite progreso. Entrada: el canal derecho (sistema) de los segmentos WAV
  estéreo de la sesión, no `audio.wav` (que mezcla los dos). El micrófono sigue siendo «Tú».
- **Alineación:** cada línea del sistema recibe el hablante con más solape. Si dentro de la línea hay un
  cambio con ≥0,5 s de cada lado, **se parte**: hay que pedir a Whisper marcas de tiempo por token
  (`set_token_timestamps`, hoy `no_timestamps`) y cortar el texto en el cambio; alternativa más cara:
  volver a transcribir solo las líneas mezcladas, cortadas en el cambio.
- **Nombres:** «Hablante 1..N» por orden de aparición; los grupos con <20 s se funden en el más
  parecido. Los nombres son texto, así que `rename_speaker` / fusionar de `crates/app/src/meeting.rs`
  funcionan sin cambios. Si falla o no hay modelo, se queda «Otros».
- **Protocolo:** `Line` necesita un campo opcional (`speaker: Option<String>`, `#[serde(default)]`) y
  `engine_worker.rs` usarlo en vez de `lane.speaker()`.
- **Modelos:** dos entradas nuevas en el catálogo de `crates/meeting/src/models.rs`, pero con URL propia
  (hoy `ModelSpec` construye la URL con la base de Whisper en Hugging Face; los de diarización están en
  GitHub Releases de k2-fsa). Descarga opcional ~31 MB, con su interruptor en Ajustes de Reuniones.
- **Compilación:** `sherpa-onnx` con `features = ["shared"]` en el worker (la variante estática MT choca
  con el CRT /MD de whisper.cpp); `x.ps1 worker` copia las dos DLL junto a `folio-meeting-worker.exe`.
- **En vivo:** no. Lo probado (embedding por enunciado + clustering en línea) da 42 % de DER y no
  trocea los enunciados mezclados. Lo razonable es seguir con «Otros» durante la grabación y reetiquetar
  al detener.

Ficheros que cambiarían: `crates/meeting-worker/Cargo.toml`, `crates/meeting-worker/src/main.rs`
(timestamps por token), `crates/meeting/src/session.rs`, `proto.rs`, `models.rs`, nuevo
`crates/meeting/src/diar.rs`, `x.ps1`, `crates/app/src/engine_worker.rs`, `meeting_models.rs` y
`meeting_settings.rs` (descarga e interruptor), tests.

Estimación: diarización + fusión + nombres en el worker 2 d; partir líneas con timestamps de Whisper
2 d; catálogo/descarga/ajustes 1 d; memoria en reuniones largas (bloques) 1–2 d; pruebas en la app y
con el dueño 1 d. **6–8 días.**

## Riesgos

- Sobresegmentación en audio real (umbral y fusión ajustados sobre un solo fragmento).
- Memoria en reuniones de más de 45 min.
- Interjecciones cortas casi siempre mal atribuidas.
- Si el micrófono capta los altavoces, el eco ya se filtra por texto (`dedupe_echo`), pero la voz del
  dueño no está en la pista del sistema: no se confunde.
- Timestamps por token de whisper.cpp imprecisos (±0,3–0,5 s): los cortes caerán a veces una palabra
  antes o después.

## Sin verificar

- Licencia de `nemo_en_titanet_small` (solo vi la de TitaNet Large).
- Que la conversión ONNX de k2-fsa de pyannote-seg-3.0 pueda redistribuirse sin las condiciones de HF
  (el modelo es MIT y el archivo trae la licencia MIT; las condiciones de HF son de acceso, no de licencia).
- DER sobre audio real con referencia (no hay); cuántas voces distintas hay en el fragmento (no se
  escuchó).
- Memoria y tiempo de 1 h (extrapolado), diarización por bloques, y el corte de líneas con timestamps de
  Whisper (descrito, no prototipado).
- GPU: no probada (solo existe la variante CUDA de ORT).
- Las cifras de DER publicadas por pyannote y `speakrs` son de sus autores.

## Reproducir

`$env:CARGO_TARGET_DIR='E:\fdz'; ./x.ps1 build --release -p folio-meeting --features diar-spike --example diar`
y luego `diar kokoro|mix|run` (cabecera de `examples/diar.rs`; variables `DIAR_MERGE`, `DIAR_SHIFT`,
`DIAR_LIVE`). Los modelos se bajan de las releases de k2-fsa citadas arriba.

## Banco de pruebas y agrupación de toda la reunión (2026-12-15)

Queja del dueño: la separación «a veces junta a varias personas en una y a veces parte a una en dos».
Diagnóstico sobre el código de entonces: las particiones venían del emparejamiento entre bloques de 20 min
(voraz, uno a uno, a coseno ≥ 0,5: si un bloque partía a alguien en dos grupos, solo uno podía unirse a la
persona de la reunión); las fusiones, de la regla del 5 % por bloque (todo grupo por debajo, 2–20 s, se
unía al más parecido aunque no se pareciera).

### Banco de pruebas

- `crates/meeting/examples/diar_voices.py`: frases de reunión (45 largas y 12 interjecciones, español e
  inglés) dichas por voces **Piper** (archivos `vits-piper-*` de la release `tts-models` de k2-fsa, con
  `piper-tts` de PyPI en un entorno virtual). Solo texto sintético: ninguna grabación de nadie.
- `crates/meeting/examples/diarbench.rs` (`--features diar-spike`):
  - `mix` hace la llamada: cada participante con su «micrófono» (paso alto 80–250 Hz, paso bajo
    3,4–7,5 kHz, sala Schroeder de 0,15–0,45 s, ±4 dB), turnos de 1,5–30 s, 15 % de interjecciones de una
    palabra (la mitad dentro del turno de otro), 15 % de solapes de 0,3–1,5 s, ruido de fondo de unos
    −50 dBFS y, al final, **Opus 16 kb/s modo VoIP** (`ffmpeg`). Participantes callados con su parte del
    habla (`voz:0.04`) y `shift=voz[:factor]`: desde el 40 % de la llamada esa voz suena más aguda y rápida
    (×1,07, o ×1,02), con otro micrófono y 5 dB menos, y sigue siendo la misma persona.
  - `run` pasa la llamada por **el código de Folio** (`speakers::diarize`, los mismos modelos y bloques que
    el worker) y puntúa: DER por tramas de 10 ms (asignación óptima, solapes incluidos, sin collar);
    hablantes hallados frente a reales; **particiones** (una voz real con ≥ 2 etiquetas que son sobre todo
    suyas, cada una con ≥ 15 % de su habla y ≥ 3 s) y **fusiones** (una etiqueta con ≥ 30 % del habla de
    dos o más voces), contadas aparte. Guarda en una caché los turnos de sherpa y las huellas por trozo de
    audio, así que cambiar la agrupación se vuelve a medir en segundos. `DIAR_LEGACY=1` aplica la
    agrupación anterior a los mismos grupos (reproduce exactamente la línea base), `DIAR_TUNE` cambia los
    umbrales y `DIAR_DUMP` vuelca cada grupo con su voz real y su huella para analizar parecidos.
- 14 llamadas (5, 25 y 50 min: los bloques de 20 min se ejercitan con 2 y 3 bloques). **Ajuste** (`t*`):
  voces `es_ES-davefx`, `es_ES-sharvard` (las dos), `es_MX-ald` y 12 voces de `en_US-libritts_r`.
  **Reservadas** (`h*`, no usadas para elegir): `es_ES-carlfm`, `es_MX-claude`, `es_AR-daniela` y otras 10
  voces de `libritts_r`. Casos: `q` = con participantes callados (1,4–5,7 % del habla), `shift` = misma
  persona con la voz cambiada ×1,07, `mic` = cambio de micrófono ×1,02.
- Coste: en este contenedor (4 núcleos, sin GPU) sherpa tarda 0,10–0,29 × tiempo real; la caché pesa
  poco y las llamadas ~550 MB (en `scratchpad`, nunca en el repositorio).

**Cuidado con las voces de `libritts_r`:** son 904 hablantes de un mismo modelo y se parecen mucho entre
sí: entre personas distintas el coseno de las huellas llega a 0,76 (en las voces Piper de modelos
distintos, ≤ 0,35; en audio real se midió ≤ 0,37, y una misma persona real 0,58–0,84). Son un caso «voces
muy parecidas», más difícil que lo normal en ese lado; en el otro (misma persona) el TTS es más fácil que
la realidad (0,86–0,97). Por eso los umbrales no se subieron hasta donde las separaría siempre: habría
partido personas reales.

### Qué cambió (`crates/meeting/src/speakers.rs`)

1. **Agrupación de toda la reunión** (`cluster`): los bloques siguen sirviendo para segmentar (memoria
   acotada, `groups`), pero las huellas de todos los grupos de todos los bloques se agrupan juntas, con
   enlace medio ponderado por habla (hasta 60 s por huella). Adiós al emparejamiento uno a uno.
2. **Margen dentro de un bloque** (`block_margin` 0,15): dos grupos que hablan en un mismo bloque ya los
   separó la segmentación (compara muchas ventanas cortas), así que unirlos pide 0,70 en vez de 0,55. Sin
   este margen, la agrupación global juntaba las voces parecidas de `libritts` (0 particiones pero 11
   fusiones, ver la tabla de pasos).
3. **Hablantes pequeños**: un grupo con menos de 60 s (o de una décima del habla, en llamadas cortas) se
   une al más parecido solo si se parece (≥ 0,45; ≥ 0,55 si comparten bloque); si no, se queda con nombre
   propio si tiene ≥ 15 s (o una vigésima parte del habla, mínimo 2 s); lo que quede por debajo es una
   huella suelta y va al más parecido.
4. **Número de personas esperado** (opcional): mientras haya más hablantes grandes que los esperados, se
   unen grupos desde 0,42 (+ el margen de bloque); con los esperados o menos, el umbral normal. Nunca
   obliga a una cuenta: un esperado de más no inventa a nadie y uno de menos solo une lo que se parece.
   Un umbral más estricto por debajo de lo esperado midió peor (los trozos que deja sueltos caen en la
   regla de pequeños).
5. **Registro sin datos privados**: al terminar, el worker emite un `log` solo con números («hablantes:
   bloques 3 · grupos 70 → hablantes 5 (previstos -) · pequeños: 4 unidos, 0 propios, 3 sueltos ·
   parecido máx. entre hablantes 0,62 · unión más floja 0,57»). Un «parecido máx.» alto apunta a una
   persona partida; una «unión más floja» baja, a dos personas juntas. Nunca audio, texto ni nombres.

Coste de CPU: el mismo (los modelos hacen exactamente las mismas llamadas; agrupar 93 grupos lleva
milisegundos).

### Resultados (DER · hallados · particiones/fusiones)

| caso | reales | antes | ahora | ahora, esperados bien | esperados +2 | esperados −1 |
|---|---|---|---|---|---|---|
| t1 2 voces es, 5 min | 2 | 1,1 % · 2 · 0/0 | 1,1 % · 2 · 0/0 | 1,1 % · 2 · 0/0 | 1,1 % · 2 · 0/0 | 1,1 % · 2 · 0/0 |
| t2 4 es, una callada, 25 min | 4 | 1,7 % · 4 · 0/0 | 1,7 % · 4 · 0/0 | 1,7 % · 4 · 0/0 | 1,7 % · 4 · 0/0 | 1,7 % · 4 · 0/0 |
| t3 5 (dos calladas), 50 min | 5 | 4,8 % · 4 · 0/1 | 2,5 % · 5 · 0/0 | 2,5 % · 5 · 0/0 | 2,5 % · 5 · 0/0 | 2,5 % · 5 · 0/0 |
| t4 3 es, voz cambiada ×1,07, 25 min | 3 | 12,9 % · 4 · 1/0 | 12,9 % · 4 · 1/0 | 1,6 % · 3 · 0/0 | 12,9 % · 4 · 1/0 | 1,6 % · 3 · 0/0 |
| t5 6 en, una callada (1,7 %), 25 min | 6 | 5,6 % · 5 · 0/2 | 5,9 % · 5 · 0/1 | 5,9 % · 5 · 0/1 | 5,9 % · 5 · 0/1 | 5,9 % · 5 · 0/1 |
| t6 4 en, cambiada + callada, 50 min | 4 | 17,4 % · 3 · 0/2 | 19,6 % · 4 · 1/1 | 19,6 % · 4 · 1/1 | 19,6 % · 4 · 1/1 | 7,7 % · 3 · 0/1 |
| t7 8 en, dos calladas, 50 min | 8 | 10,6 % · 8 · 0/2 | 3,6 % · 8 · 0/0 | 3,6 % · 8 · 0/0 | 3,6 % · 8 · 0/0 | 16,9 % · 7 · 0/1 |
| t8 4 mixtas, cambio de micro ×1,02, 25 min | 4 | 1,9 % · 4 · 0/0 | 1,9 % · 4 · 0/0 | 1,9 % · 4 · 0/0 | 1,9 % · 4 · 0/0 | 1,9 % · 4 · 0/0 |
| **ajuste, media** | | **7,0 % · 4 mal contados · 1/7** | **6,2 % · 2 · 2/2** | **4,7 % · 1 · 1/2** | 6,2 % · 2 · 2/2 | 4,9 % · 3 · 0/3 |
| h1 3 es, 5 min | 3 | 1,7 % · 3 · 0/0 | 1,7 % · 3 · 0/0 | 1,7 % · 3 · 0/0 | 1,7 % · 3 · 0/0 | 1,7 % · 3 · 0/0 |
| h2 4 (es + en callada), 25 min | 4 | 4,2 % · 3 · 0/1 | 1,9 % · 4 · 0/0 | 1,9 % · 4 · 0/0 | 1,9 % · 4 · 0/0 | 1,9 % · 4 · 0/0 |
| h3 5 en, una callada, 50 min | 5 | 3,6 % · 5 · 0/0 | 3,0 % · 5 · 0/0 | 3,0 % · 5 · 0/0 | 3,0 % · 5 · 0/0 | 25,3 % · 4 · 0/1 |
| h4 3 en, voz cambiada ×1,07, 25 min | 3 | 20,5 % · 4 · 1/0 | 20,5 % · 4 · 1/0 | 3,2 % · 3 · 0/0 | 20,5 % · 4 · 1/0 | 3,2 % · 3 · 0/0 |
| h5 6 en, una callada (1,4 %), 25 min | 6 | 14,3 % · 5 · 0/2 | 4,6 % · 6 · 0/0 | 4,6 % · 6 · 0/0 | 4,6 % · 6 · 0/0 | 4,6 % · 6 · 0/0 |
| h6 4 mixtas, cambio de micro ×1,02, 25 min | 4 | 2,9 % · 4 · 0/0 | 2,9 % · 4 · 0/0 | 2,9 % · 4 · 0/0 | 2,9 % · 4 · 0/0 | 2,9 % · 4 · 0/0 |
| **reservadas, media** | | **7,9 % · 3 mal contados · 1/3** | **5,8 % · 1 · 1/0** | **2,9 % · 0 · 0/0** | 5,8 % · 1 · 1/0 | 6,6 % · 1 · 0/1 |

Pasos (14 llamadas, sin esperados): antes 7,4 % · 7 mal contados · 2/10; agrupación global + regla de
pequeños sin margen de bloque 13–15 % · 5 · 0/11–12 (juntaba las voces parecidas); con el margen 0,15
(lo elegido) **6,0 % · 3 · 3/2**. Rejilla: `join` 0,5/0,55/0,6 × margen 0/0,1/0,15/0,2 × margen de
pequeños 0/0,1; `small_join` 0,4–0,55, `small_ms` 30/60 s y `keep_ms` 8/15/25 s apenas cambian nada.
Lo elegido está en el frente de las llamadas de ajuste (menos mal contados, DER a 0,3 puntos del mejor);
las reservadas se miraron en las tablas de la rejilla, así que no son del todo ciegas.

Lectura:

- **Fusiones**: de 10 a 2. Las dos que quedan son voces `libritts` de 25 s (t5) o callada + cambiada (t6),
  con huellas a 0,6–0,65 de otra persona: más parecidas que dos personas reales.
- **Particiones**: las de voz cambiada ×1,07 (t4, t6, h4) siguen sin unirse solas: el cambio es grande
  (0,53–0,65 con la voz original, dentro del mismo bloque). Con el número de personas esperado se unen
  (t4, h4). El cambio de micrófono ×1,02 nunca partió a nadie, ni antes ni ahora.
- **Esperados**: bien puestos, 1 llamada mal contada de 14 (antes 7). Con 2 de más da lo mismo que sin
  pista. Con 1 de menos une las voces `libritts` más parecidas (h3, t7: peor que sin pista); con voces de
  modelos distintos (parecido ≤ 0,35) no une a nadie.
- El DER medio incluye 1–2 % de habla perdida o inventada por la segmentación (igual antes y ahora).

### Sin verificar

- **Llamadas reales**: todo lo de arriba es TTS. El ajuste se apoya en las cifras reales anteriores
  (misma persona 0,58–0,84, distintas ≤ 0,37) y deja los umbrales bajos por eso; si en llamadas reales
  sigue partiendo a alguien dentro de un bloque, bajar `block_margin`. El registro «hablantes: …» del worker
  sirve para juzgarlo sin escuchar nada (hoy la app solo lo escribe en la consola, `[folio] meeting worker`).
- Sistemas: la agrupación es Rust puro, sin código de sistema. Linux: pruebas de `folio-meeting`, el banco
  y el worker (`--no-default-features`, solo procesador) compilados y ejecutados aquí. Windows y macOS:
  sin hacer (ni compilado aquí; la CI lo compilará al subirlo).
- La pista de asistentes la tiene que mandar la app (ver el plan); sin ella el worker separa como siempre.

Reproducir (Linux; en Windows, con `./x.ps1` y las DLL de sherpa junto al ejemplo):

```
python -m venv venv && venv/bin/pip install piper-tts
venv/bin/python crates/meeting/examples/diar_voices.py <voz.onnx> es <pool> es_davefx
cargo build --release -p folio-meeting --features diar-spike --example diarbench
diarbench mix <pool> es_davefx,es_sharvM,es_sharvF,es_ald:0.04 25 2 <calls>/t2 opus=16
diarbench run <calls>/t2.wav <calls>/t2.ref.txt <segmentación.onnx> <campplus.onnx> 4 <caché> [esperados]
```

## Grabaciones reales: pyannote community-1 (speakrs) frente al motor actual (2026-12-16)

Decisión del dueño: cambiar al motor de pyannote **speaker-diarization-community-1** solo si gana en
grabaciones **reales**; las pruebas sintéticas no valen como prueba. Rama `wip/diarizacion`.

### Resultado

**No gana con claridad: sigue el motor actual** (sherpa-onnx 2.0.4, segmentación 3.0 + CAM++, agrupación de
Folio, bloques de 20 min). community-1 queda integrado detrás de la feature `community1` del worker,
**apagada**: el worker que se distribuye no lleva speakrs ni sus modelos.

- **AMI** (4 reuniones, 92 min): gana por poco. DER exclusivo, que es lo que usa Folio (una etiqueta por
  línea), sin collar: limpio 25,8 → 24,9 y Opus 26,3 → 26,0. Confusión 3,9 → 2,9. Acierta el número de
  personas en 4 de 4 reuniones (el actual, en 3: en TS3003a junta a dos).
- **VoxConverse** (4 ficheros, 77 min, 4–9 hablantes): pierde. DER exclusivo sin collar: limpio 8,4 → 10,0 y Opus 9,1 → 11,3; con collar de 0,25 s, 4,3 → 6,4 y 5,2 → 7,8. En uedkc
  parte a una persona (8–9 hablantes de 7, confusión 9 frente a 3), y con Opus pierde más habla.
- **Todo junto** (8 grabaciones, 169 min): DER exclusivo sin collar 17,9 → 18,1 en limpio y 18,4 → 19,3 en
  Opus; con collar, 11,5 → 12,3 y 12,3 → 13,7.
- Va **unas 5× más lento**: con la máquina sin otra carga, IS1009a da RTF 0,42 frente a 0,08 (en la tabla,
  0,4–1,1 frente a 0,1–0,36, con 4 núcleos compartidos). Además no da avance intermedio. Gasta menos memoria: 380–500 MB frente a 520–1.030 MB del actual (en 92 min, 818 frente a 1.348 MB).

### Qué se midió

- **AMI Meeting Corpus** (CC BY 4.0), conjunto de prueba, audio Mix-Headset de la réplica oficial
  (`groups.inf.ed.ac.uk/ami/AMICorpusMirror`): ES2004a, IS1009a, TS3003a y EN2002a (14–36 min, 4 personas).
  Referencias RTTM y UEM «only_words» de `BUTSpeechFIT/AMI-diarization-setup` (Apache-2.0).
- **VoxConverse** (CC BY 4.0), prueba, ficheros con ≥ 4 hablantes y ≥ 10 min: uedkc, jrfaz, zqidv y vdlvr.
  El zip oficial de audio responde 401, así que el audio sale de la réplica de Hugging Face
  `diarizers-community/voxconverse` (mismos ficheros, CC BY 4.0) y los RTTM oficiales, de `joonson/voxconverse`.
  Los RTTM de VoxConverse no traen UEM: se puntúa todo el fichero.
- Cada fichero también en **Opus 16 kb/s modo VoIP** (`ffmpeg`, 48 kHz y vuelta a 16 kHz mono), como una
  llamada.
- **Reuniones de GitLab en YouTube**: no se pudo. YouTube respondió 429 y «Sign in to confirm you're not a
  bot» a yt-dlp; no intenté saltármelo (sin cookies ni rodeos).
- Puntuación (`crates/meeting/examples/diareval.rs score`): DER por tramas de 10 ms, asignación óptima
  (húngaro), solapes puntuados, UEM, collar de md-eval (±0,25 s). Coincide exactamente con pyannote.metrics
  (ES2004a: 18,64 / 11,23). «Excl.» = salida exclusiva (en el solape se queda quien tenía la palabra), que es
  lo que recibe `plan_line`: es la comparación justa para Folio. «Solap.» = la salida con solapes.
  Hablantes «grandes»: ≥ 2 % del habla o 15 s.
- Motor actual: `speakers::diarize` con los mismos modelos, bloques y umbrales que el worker (4 hilos).
  community-1: speakrs 0.8.1 en CPU (`OwnedDiarizationPipeline`, configuración por defecto, sin número de
  personas). Memoria = `VmHWM` del proceso. Contenedor Linux de 4 núcleos compartido con otros trabajos: el
  RTF es orientativo.

### Tabla

| Grabación | Versión | Motor | DER sin collar | DER 0,25 s | Fallo | FA | Confusión | Hablantes ref/hallados (grandes) |
|---|---|---|---|---|---|---|---|---|
| EN2002a | limpio | c1 (solap.) | 22.0 | 15.5 | 13.4 | 2.9 | 5.8 | 4/4 (4) |
| EN2002a | limpio | c1 (excl.) | 31.7 | 23.8 | 27.4 | 1.1 | 3.3 | 4/4 (4) |
| EN2002a | limpio | actual (solap.) | 26.0 | 18.7 | 17.0 | 2.8 | 6.2 | 4/4 (4) |
| EN2002a | limpio | actual (excl.) | 33.7 | 25.0 | 26.9 | 1.5 | 5.2 | 4/4 (4) |
| EN2002a | opus | c1 (solap.) | 23.1 | 16.6 | 15.3 | 2.4 | 5.3 | 4/4 (4) |
| EN2002a | opus | c1 (excl.) | 32.2 | 24.4 | 28.2 | 0.9 | 3.0 | 4/4 (4) |
| EN2002a | opus | actual (solap.) | 25.9 | 18.7 | 17.9 | 2.6 | 5.5 | 4/4 (4) |
| EN2002a | opus | actual (excl.) | 33.6 | 25.3 | 27.7 | 1.2 | 4.8 | 4/4 (4) |
| ES2004a | limpio | c1 (solap.) | 18.6 | 11.2 | 12.4 | 3.2 | 3.0 | 4/5 (4) |
| ES2004a | limpio | c1 (excl.) | 22.4 | 13.5 | 19.0 | 1.8 | 1.6 | 4/5 (4) |
| ES2004a | limpio | actual (solap.) | 20.0 | 12.1 | 14.1 | 3.6 | 2.4 | 4/4 (4) |
| ES2004a | limpio | actual (excl.) | 22.7 | 13.6 | 18.7 | 2.4 | 1.6 | 4/4 (4) |
| ES2004a | opus | c1 (solap.) | 19.3 | 11.8 | 12.8 | 3.0 | 3.5 | 4/5 (4) |
| ES2004a | opus | c1 (excl.) | 22.5 | 13.7 | 19.1 | 1.7 | 1.7 | 4/5 (4) |
| ES2004a | opus | actual (solap.) | 20.8 | 12.7 | 14.6 | 3.3 | 2.9 | 4/4 (4) |
| ES2004a | opus | actual (excl.) | 23.1 | 14.0 | 18.7 | 2.1 | 2.3 | 4/4 (4) |
| IS1009a | limpio | c1 (solap.) | 19.6 | 11.6 | 8.6 | 5.6 | 5.5 | 4/4 (4) |
| IS1009a | limpio | c1 (excl.) | 22.6 | 13.5 | 15.7 | 3.1 | 3.8 | 4/4 (4) |
| IS1009a | limpio | actual (solap.) | 21.0 | 12.5 | 10.4 | 4.9 | 5.7 | 4/4 (4) |
| IS1009a | limpio | actual (excl.) | 23.6 | 13.8 | 15.1 | 3.5 | 5.0 | 4/4 (4) |
| IS1009a | opus | c1 (solap.) | 22.1 | 15.0 | 12.3 | 4.9 | 4.9 | 4/4 (4) |
| IS1009a | opus | c1 (excl.) | 25.2 | 17.0 | 18.6 | 2.8 | 3.9 | 4/4 (4) |
| IS1009a | opus | actual (solap.) | 21.5 | 13.6 | 12.6 | 4.7 | 4.3 | 4/4 (4) |
| IS1009a | opus | actual (excl.) | 23.7 | 14.8 | 16.6 | 3.2 | 3.8 | 4/4 (4) |
| TS3003a | limpio | c1 (solap.) | 17.5 | 12.7 | 11.5 | 2.8 | 3.3 | 4/4 (4) |
| TS3003a | limpio | c1 (excl.) | 18.1 | 12.8 | 13.1 | 2.4 | 2.6 | 4/4 (4) |
| TS3003a | limpio | actual (solap.) | 17.6 | 11.5 | 11.3 | 3.1 | 3.2 | 4/3 (3) |
| TS3003a | limpio | actual (excl.) | 17.8 | 11.5 | 12.1 | 2.9 | 2.8 | 4/3 (3) |
| TS3003a | opus | c1 (solap.) | 19.7 | 14.8 | 13.8 | 2.4 | 3.5 | 4/4 (4) |
| TS3003a | opus | c1 (excl.) | 20.2 | 14.9 | 15.0 | 2.1 | 3.1 | 4/4 (4) |
| TS3003a | opus | actual (solap.) | 19.2 | 13.2 | 13.0 | 2.8 | 3.5 | 4/3 (3) |
| TS3003a | opus | actual (excl.) | 19.4 | 13.2 | 13.7 | 2.5 | 3.2 | 4/3 (3) |
| jrfaz | limpio | c1 (solap.) | 6.5 | 3.9 | 4.0 | 0.9 | 1.6 | 9/9 (9) |
| jrfaz | limpio | c1 (excl.) | 10.5 | 7.1 | 9.2 | 0.3 | 0.9 | 9/9 (9) |
| jrfaz | limpio | actual (solap.) | 7.2 | 4.2 | 4.2 | 1.0 | 2.0 | 9/9 (9) |
| jrfaz | limpio | actual (excl.) | 10.7 | 7.0 | 8.6 | 0.4 | 1.7 | 9/9 (9) |
| jrfaz | opus | c1 (solap.) | 9.6 | 7.4 | 7.3 | 0.6 | 1.7 | 9/9 (9) |
| jrfaz | opus | c1 (excl.) | 13.3 | 10.4 | 12.3 | 0.2 | 0.9 | 9/9 (9) |
| jrfaz | opus | actual (solap.) | 8.1 | 5.3 | 5.5 | 0.8 | 1.8 | 9/9 (9) |
| jrfaz | opus | actual (excl.) | 11.6 | 8.2 | 9.9 | 0.3 | 1.4 | 9/9 (9) |
| uedkc | limpio | c1 (solap.) | 13.2 | 11.0 | 1.7 | 2.5 | 8.9 | 7/8 (8) |
| uedkc | limpio | c1 (excl.) | 12.9 | 10.7 | 1.7 | 2.2 | 9.0 | 7/8 (8) |
| uedkc | limpio | actual (solap.) | 6.8 | 4.3 | 1.1 | 2.6 | 3.0 | 7/6 (6) |
| uedkc | limpio | actual (excl.) | 6.5 | 4.1 | 1.1 | 2.4 | 3.1 | 7/6 (6) |
| uedkc | opus | c1 (solap.) | 13.6 | 11.5 | 3.0 | 2.1 | 8.5 | 7/9 (8) |
| uedkc | opus | c1 (excl.) | 13.4 | 11.3 | 3.0 | 1.8 | 8.6 | 7/9 (7) |
| uedkc | opus | actual (solap.) | 7.1 | 4.7 | 1.8 | 2.2 | 3.1 | 7/6 (6) |
| uedkc | opus | actual (excl.) | 6.9 | 4.6 | 1.8 | 2.1 | 3.1 | 7/6 (6) |
| vdlvr | limpio | c1 (solap.) | 4.4 | 1.6 | 0.8 | 3.2 | 0.5 | 4/4 (4) |
| vdlvr | limpio | c1 (excl.) | 4.7 | 1.6 | 1.8 | 2.5 | 0.3 | 4/4 (4) |
| vdlvr | limpio | actual (solap.) | 4.6 | 1.6 | 0.6 | 3.3 | 0.7 | 4/4 (4) |
| vdlvr | limpio | actual (excl.) | 4.8 | 1.6 | 1.7 | 2.6 | 0.5 | 4/4 (4) |
| vdlvr | opus | c1 (solap.) | 4.4 | 1.7 | 1.0 | 2.9 | 0.5 | 4/4 (4) |
| vdlvr | opus | c1 (excl.) | 4.8 | 1.8 | 2.1 | 2.3 | 0.4 | 4/4 (4) |
| vdlvr | opus | actual (solap.) | 4.4 | 1.5 | 0.8 | 3.1 | 0.6 | 4/4 (4) |
| vdlvr | opus | actual (excl.) | 5.0 | 1.8 | 1.7 | 2.7 | 0.6 | 4/4 (4) |
| zqidv | limpio | c1 (solap.) | 12.2 | 6.0 | 4.4 | 2.8 | 4.9 | 8/8 (8) |
| zqidv | limpio | c1 (excl.) | 12.3 | 6.1 | 5.5 | 2.3 | 4.5 | 8/8 (8) |
| zqidv | limpio | actual (solap.) | 12.3 | 4.8 | 3.5 | 3.7 | 5.2 | 8/8 (8) |
| zqidv | limpio | actual (excl.) | 12.0 | 4.8 | 4.2 | 2.8 | 5.0 | 8/8 (8) |
| zqidv | opus | c1 (solap.) | 13.7 | 7.4 | 5.4 | 2.5 | 5.8 | 8/8 (8) |
| zqidv | opus | c1 (excl.) | 13.9 | 7.6 | 6.4 | 2.0 | 5.5 | 8/8 (8) |
| zqidv | opus | actual (solap.) | 13.3 | 6.1 | 3.9 | 2.8 | 6.7 | 8/8 (8) |
| zqidv | opus | actual (excl.) | 13.4 | 6.2 | 4.6 | 2.4 | 6.3 | 8/8 (8) |

| Conjunto | Versión | Motor | DER sin collar | DER 0,25 s | Confusión | Recuento correcto |
|---|---|---|---|---|---|---|
| AMI | limpio | c1 (solap.) | 19.8 | 13.3 | 4.5 | 4/4 |
| AMI | limpio | c1 (excl.) | 24.9 | 17.3 | 2.9 | 4/4 |
| AMI | limpio | actual (solap.) | 21.8 | 14.6 | 4.6 | 3/4 |
| AMI | limpio | actual (excl.) | 25.8 | 17.5 | 3.9 | 3/4 |
| AMI | opus | c1 (solap.) | 21.3 | 15.0 | 4.4 | 4/4 |
| AMI | opus | c1 (excl.) | 26.0 | 18.7 | 2.9 | 4/4 |
| AMI | opus | actual (solap.) | 22.5 | 15.3 | 4.2 | 3/4 |
| AMI | opus | actual (excl.) | 26.3 | 18.3 | 3.7 | 3/4 |
| Todo | limpio | c1 (solap.) | 14.9 | 9.8 | 4.3 | 7/8 |
| Todo | limpio | c1 (excl.) | 18.1 | 12.3 | 3.2 | 7/8 |
| Todo | limpio | actual (solap.) | 15.3 | 9.6 | 3.7 | 6/8 |
| Todo | limpio | actual (excl.) | 17.9 | 11.5 | 3.2 | 6/8 |
| Todo | opus | c1 (solap.) | 16.3 | 11.3 | 4.3 | 7/8 |
| Todo | opus | c1 (excl.) | 19.3 | 13.7 | 3.3 | 8/8 |
| Todo | opus | actual (solap.) | 15.9 | 10.3 | 3.6 | 6/8 |
| Todo | opus | actual (excl.) | 18.4 | 12.3 | 3.3 | 6/8 |
| VoxConverse | limpio | c1 (solap.) | 8.9 | 5.6 | 4.0 | 3/4 |
| VoxConverse | limpio | c1 (excl.) | 10.0 | 6.4 | 3.7 | 3/4 |
| VoxConverse | limpio | actual (solap.) | 7.5 | 3.7 | 2.6 | 3/4 |
| VoxConverse | limpio | actual (excl.) | 8.4 | 4.3 | 2.5 | 3/4 |
| VoxConverse | opus | c1 (solap.) | 10.2 | 7.0 | 4.1 | 3/4 |
| VoxConverse | opus | c1 (excl.) | 11.3 | 7.8 | 3.8 | 4/4 |
| VoxConverse | opus | actual (solap.) | 8.0 | 4.3 | 2.9 | 3/4 |
| VoxConverse | opus | actual (excl.) | 9.1 | 5.2 | 2.7 | 3/4 |

(«Todo» = AMI + VoxConverse, ponderado por minutos puntuados; «Recuento correcto» = hablantes grandes hallados = reales.)

Por grabación (RTF y pico de memoria, limpio / Opus):

| Grabación | Min | Actual RTF | Actual MB | c1 RTF | c1 MB | Hablantes actual / c1 |
|---|---|---|---|---|---|---|
| ES2004a | 17.5 | 0.23 / 0.21 | 609 / 616 | 0.49 / 0.51 | 398 / 398 | 4 / 4 — 5 / 5 |
| IS1009a | 14.0 | 0.13 / 0.20 | 518 / 554 | 0.90 / 0.65 | 382 / 381 | 4 / 4 — 4 / 4 |
| TS3003a | 25.1 | 0.09 / 0.20 | 786 / 811 | 0.56 / 0.67 | 434 / 434 | 3 / 3 — 4 / 4 |
| EN2002a | 35.7 | 0.26 / 0.19 | 1030 / 967 | 0.76 / 0.82 | 502 / 502 | 4 / 4 — 4 / 4 |
| uedkc | 20.0 | 0.10 / 0.32 | 646 / 684 | 0.75 / 1.08 | 410 / 410 | 6 / 6 — 8 / 9 |
| jrfaz | 20.0 | 0.29 / 0.24 | 673 / 679 | 0.92 / 0.76 | 408 / 413 | 9 / 9 — 9 / 9 |
| zqidv | 16.9 | 0.26 / 0.36 | 601 / 623 | 0.74 / 0.68 | 396 / 396 | 8 / 8 — 8 / 8 |
| vdlvr | 20.0 | 0.34 / 0.36 | 642 / 650 | 0.94 / 0.44 | 405 / 410 | 4 / 4 — 4 / 4 |

### Reuniones largas y cosido

- **92 min seguidos** (las 4 de AMI pegadas, 16 personas distintas): community-1 en una sola pasada,
  pico de 818 MB, RTF 0,88; DER exclusivo 26,3 % (solap. 21,1 %), 17 hablantes, 16 grandes.
  El motor actual en el mismo fichero: pico de 1.348 MB, RTF 0,07 (sin otra carga); DER exclusivo 27,1 %
  (solap. 22,6 %), 15 hablantes (junta a dos). En reuniones largas community-1 sale algo mejor y con menos memoria.
- Folio pasa community-1 por tramos de hasta 120 min (`speakers::WHOLE_MS`) y cose los tramos por la huella
  de cada hablante (coseno ≥ 0,6, `STITCH`). Comprobado en EN2002a con tramos de 12 min (3 tramos): 31,6 %
  frente a 31,7 % en una pasada, 4 hablantes; el registro da «parecido máx. entre hablantes 0,56» y «unión
  más floja 0,94». 0,56 está cerca de 0,6: el umbral sale de un solo caso.

### Integración (queda en el código, apagada)

- `crates/meeting/src/community1.rs` (feature `community1` de `folio-meeting`): `Diarizer` sobre speakrs,
  todo bajo `catch_unwind`, salida exclusiva y huellas (`speaker_centroids`, WeSpeaker ResNet34, 256 valores).
- `speakers.rs`: motores «de reunión entera» (`Diarizer::whole`), `separate` / `separate_whole` con tramos
  y cosido, respaldo automático (`Diarizer::fallback`) si el motor falla, huellas por hablante para el evento
  `voices` (protocolo 7): `campp` (media de CAM++ por hablante, normalizada) con el motor actual,
  `wespeaker-resnet34` con community-1.
- Protocolo 8: `SpeakerModels.community1` (carpeta con los 9 ficheros; opcional y compatible hacia atrás).
  Un worker sin la feature lo ignora y lo dice en el registro.
- `models.rs`: `COMMUNITY1_MODELS` (9 ficheros con SHA-256, de `avencera/speakrs-models` en la revisión
  `67f963b6a1d94fcd4678948237b3cc8bd69bf1d8`, exportación de community-1 a safetensors/npy hecha por el autor de
  speakrs) y `community1_dir`. La app no los ofrece para descargar.
- Si algún día se enciende: compilar el worker con `--features community1`, ofrecer los modelos en la app
  y volver a poner la atribución CC BY 4.0 en `licenses/extra.json` (estuvo en el commit 713f2f4).

### Prueba de principio a fin del worker (Linux)

Con el arreglo de libstdc++ (14beb82), `real_worker` con un tramo de 5 min de AMI ES2004a y Whisper tiny:
con community-1 compilado, 4 hablantes, evento `voices` con una huella de 256 valores y una muestra limpia
de 5 s por hablante, pico de 560 MB. Con el worker por defecto: registra «community-1 not in this build», separa con el motor actual en 4 hablantes, `voices` con `campp` (512 valores) y pico de 615 MB. Las dos pasadas terminan (`finished`).

### Sin verificar

- Windows y macOS: sin hacer (nada de esto se compiló aquí en esos sistemas; speakrs usa Accelerate en
  macOS). CoreML: sin hacer.
- Solo 8 grabaciones; el resultado de VoxConverse lo deciden sobre todo uedkc y las versiones Opus.
- Reproducir: `cargo build --release -p folio-meeting --features diar-eval --example diareval`;
  `diareval hyp folio|speakrs …`, `diareval exclusive`, `diareval score <ref.rttm> <uem|-> <hyp.rttm> <collar>`.
  Cifras en `crates/meeting/eval/2026-12-16/` (solo números).
