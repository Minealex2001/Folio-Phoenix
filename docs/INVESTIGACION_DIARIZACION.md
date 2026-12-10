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
