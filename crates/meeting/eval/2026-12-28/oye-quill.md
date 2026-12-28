# «Oye Quill»: medidas (2026-12-28)

Código medido: `folio_meeting::wake` con `examples/wake.rs`, el mismo que usaría la app. Solo voces sintéticas y grabaciones públicas (FLEURS); ningún
micrófono. **Ninguna persona ha probado la frase todavía.**

**Conclusión: no llega al listón** (85 % oído en limpio y como mucho 1 falsa alarma por hora de habla). Con voces y frases que no se usaron para
ajustar oye el 82 % (90 % si sigue una orden, 66 % la frase suelta) y se despierta con frases parecidas. El dueño, con estas cifras, decidió ofrecerlo como un ajuste
normal, apagado de serie (2026-12-28).

## Oído, con voces y frases reservadas

Supertonic-2, 10 voces, español, tres velocidades. «Suelta»: «Oye Quill.» y nada más. «Con orden»: seis órdenes nuevas detrás.

| Sensibilidad «Normal» | Suelta (60) | Con orden (120) |
|---|---|---|
| Limpio | 40 (66 %) | 108 (90 %) |
| Flojo (pico a −38 dBFS) | 40 (66 %) | 108 (90 %) |
| Lejos (eco de sala simulado, 3 m, y flojo) | 41 (68 %) | 106 (88 %) |
| Ruido rosa, SNR 15 dB | 30 (50 %) | 104 (86 %) |
| Ruido rosa, SNR 5 dB | 29 (48 %) | 97 (80 %) |
| Otra persona hablando detrás, 10 dB por debajo | 26 (43 %) | 83 (69 %) |

En limpio, «Baja»: 40 y 107; «Alta»: 41 y 108. Por voz (Normal, suelta y con orden, de 18): entre 11 (M1) y 17 (M4).

## Falsas alarmas

| | Baja | Normal | Alta |
|---|---|---|---|
| Habla real en español, FLEURS es_419 dev y test, 4,55 h | 1 (0,2/h) | 3 (0,7/h) | 28 (6/h) |
| Habla real en inglés, FLEURS en_us test, 1,83 h | – | 2 (1,1/h) | – |
| Frases parecidas en español, reservadas (200) | 23 (11 %) | 62 (31 %) | 81 (40 %) |
| Frases parecidas en inglés, reservadas (60) | 0 | 0 | 3 |

- FLEURS es texto **leído**: casi no tiene ningún «oye». En una conversación habrá más; la fila de las frases parecidas es la que lo avisa.
- El español de FLEURS también se miró mientras se elegía el método (falsas alarmas); las frases y voces reservadas, no.
- Las que más la despiertan: «Oye, Aquiles…», «Oye, quince euros…», «Voy a quinientos metros», «…quilla…», «Oye, aquel libro…».
- «Alta» no oye más y falla mucho más: no debería ofrecerse así. «Baja» oye aquí lo mismo que «Normal» con la tercera parte de fallos; en las voces de
  ajuste oía menos (abajo). Entre las dos decide una prueba con personas.

## Voces de ajuste (no valen como resultado)

En limpio, suelta / con orden:

| Voces | Baja | Normal | Alta |
|---|---|---|---|
| Piper en español (9) | 52/72, 79/108 | 57/72, 90/108 | 60/72, 93/108 |
| Kokoro (54 voces, muchas con acento de otro idioma) | 103/108, 97/108 | 104/108, 103/108 | 107/108, 103/108 |
| eSpeak | 12/16, 14/24 | 13/16, 16/24 | 12/16, 18/24 |
| Italiano, portugués y catalán leyendo español | 3/6, 6/12 | 3/6, 6/12 | 5/6, 7/12 |
| Frases parecidas (420) | 61 | 108 | 149 |

## Coste

Un núcleo compartido de x86: 0,03–0,08 s de cálculo por segundo **de habla**; en silencio solo se mide el volumen. 90 MB de memoria. Sin medir en un
teléfono.

## «Hola Quill», solo como idea

Mismo método, sin ajustar, otras frases con las mismas 10 voces: suelta 16/30 (53 %), con orden 56/60 (93 %); 13 de 60 frases parecidas la despiertan
(«Hola, Quique…», «Hola, aquí…»); 0 en 1,7 h de habla real. No arregla la frase suelta: el problema es «Quill» al final, no «Oye».

## Lo que podría llegar al listón

Un detector entrenado para esta frase, con miles de ejemplos sintéticos y habla real en contra, en lugar de un modelo general de sonidos. Y grabaciones
de personas que quieran prestarlas para medirlo.

## Modelo

[bookbot/sherpa-onnx-zipformer-streaming-robust-es-v0](https://huggingface.co/bookbot/sherpa-onnx-zipformer-streaming-robust-es-v0), revisión
`84292e7be72913202e1cf857ca76a8ae7cbc5760`: Zipformer que escribe fonemas del español (Common Voice y SLR72). Su ficha declara `license: apache-2.0`
([texto](https://www.apache.org/licenses/LICENSE-2.0)): permite uso comercial y redistribuir conservando licencia y avisos. En el repositorio no hay
fichero LICENSE aparte. La v1 es CC-BY-NC-SA y no sirve.

| Fichero | Bytes | SHA-256 |
|---|---|---|
| `encoder-epoch-80-avg-3-chunk-16-left-128.int8.onnx` | 26 216 198 | `60f6af003fd024ade3eee6e7cd68f601d503f41cb0119de4d14f2440de5aac1e` |
| `decoder-epoch-80-avg-3-chunk-16-left-128.int8.onnx` | 303 119 | `b91e365a213ad4b1a65d121912835c5161264eeecb97855309d5ee1e4035d01c` |
| `joiner-epoch-80-avg-3-chunk-16-left-128.int8.onnx` | 19 987 | `edd5093e1cb558901089cb09279323d6c69ce053634c6abd9d9370f0ec0f66a5` |
| `tokens.txt` (va en el código) | 203 | `f163314c4e5d358bdad8317b53b62123e9993cc3932a5828a7834dd1ef867ffa` |

Descartados: los modelos oficiales de palabra clave de sherpa-onnx (gigaspeech 3.3M y zh-en 3M): transcriben el español como ruido.
