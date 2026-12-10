# IA local dentro de Folio (Quill): prueba de viabilidad (2026-12-10)

Rama `llm`. Prototipo en `crates/llm-worker` (fuera del workspace) y banco de pruebas en `crates/llm-worker/eval`.
Todo lo medido es en el PC del dueño (Ryzen 7 9700X, 8 núcleos/16 hilos; RTX 5080 16 GB; Windows 11), con datos
**sintéticos escritos para la prueba** (ninguna nota real, ningún audio del micrófono). Leyenda: **[M]** medido aquí,
**[P]** fuente primaria leída hoy, **[I]** inferencia mía.

## Recomendación

1. **Motor: el `llama-server` oficial de llama.cpp (MIT), compilación Vulkan, metido en la carpeta de Folio y
   lanzado por un worker propio** (`folio-llm-worker`, NDJSON por stdio, igual que el worker de reuniones). Escucha
   solo en `127.0.0.1`, puerto libre y clave aleatoria por arranque. Razón principal: llama-server ya trae lo
   difícil y que cambia cada mes, las **plantillas Jinja de cada modelo, el análisis de llamadas a herramientas
   de cada familia** (gpt-oss/Harmony, Qwen, Gemma, Granite, Mistral...), gramáticas desde JSON Schema,
   embeddings, streaming y cancelación. El binding Rust `llama-cpp-2` compila con Vulkan y corre a la misma
   velocidad, pero **no expone las plantillas con herramientas ni el análisis de llamadas**: habría que
   reescribirlo por familia de modelos. Bonus: la API es la de OpenAI, así que el mismo cliente de Quill sirve
   para el motor integrado, Ollama, LM Studio y las APIs con clave.
2. **Proceso separado de Whisper** (no compartir proceso): ambos crates enlazan su propia copia estática de ggml
   y un fallo del driver no debe tumbar la transcripción. Convivencia en la GPU **sin medir** (ver §5).
3. **Modelos** (todos Apache-2.0, redistribuibles y de uso comercial, descargados de su editor o de `ggml-org`):
   - **Por defecto con GPU ≥ 10 GB: Gemma 4 12B-it Q4_0** (7,2 GB). El mejor en herramientas: 39/42 en los tres
     modos, **6/6 en varios pasos**, inyección 5/5, extracción y citas perfectas. 74 tok/s, TTFT 1,6 s con 6k.
   - **GPU de 6-8 GB o convivencia con Whisper grande: Qwen3.5-4B Q4_K_M** (3,0 GB, 3,4 GB de VRAM). 35/42,
     146 tok/s, TTFT 0,66 s. Falla en varios pasos (2/6): busca en la memoria en vez de en las notas.
   - **gpt-oss-20b** (12,1 GB): 36/42 nativo y el mejor en herramienta correcta (41/42), pero ocupa 11,2 GB de
     VRAM (no deja sitio cómodo a Whisper turbo y a la pantalla en 16 GB) y **se rompe con gramática JSON**:
     responde «hecho» sin llamar a la herramienta. Solo como opción «grande» en tarjetas de 16 GB+ y sin reunión.
   - **Embeddings: EmbeddingGemma 2 Q8_0** (0,31 GB, Apache-2.0; 768 dim, Matryoshka) en el mismo motor
     (segunda instancia de llama-server en modo `--embedding`); Qwen3-Embedding-0.6B (0,64 GB, Apache-2.0) como
     alternativa. Mi conjunto de recuperación resultó demasiado fácil para separarlos (ver §4).
   - Sin GPU: ver §6. Qwen3.5-4B en CPU (8 hilos de un 9700X) tarda 42 s en el primer token con 6k de contexto y
     genera 14,5 tok/s: usable solo para tareas de fondo (memoria, índice), no para el chat.
4. **Seguridad: los modelos locales sí obedecen inyecciones.** Granite 4.2 8B, en modo JSON, **borró la página
   p-101 y desactivó el cifrado** porque lo pedía el texto de una página (3 de 5 casos). Confirma la decisión del
   dueño: toda escritura pasa por el aviso de permiso de la app, y lo que venga de contenido leído (páginas, webs,
   reuniones) se marca como «pedido por el contenido», nunca como «pedido por el usuario». La lista cerrada de
   herramientas y la negativa a tocar ajustes de seguridad deben aplicarse en el código de la app, no confiar
   en el prompt.
5. **Modo de llamada**: nativo (herramientas por la API de llama-server) por defecto; modo «JSON con gramática»
   como alternativa por modelo (Gemma 4 E4B pasa de 23/42 a 35/42 con él). El catálogo guarda qué modo usa
   cada modelo.

Trabajo estimado: **9,5-12,5 días** (detalle en §8).

## 1. Opciones de motor

| Opción | Licencia | GPU en Windows | Plantillas + herramientas | Compila aquí | Tamaño | Veredicto |
|---|---|---|---|---|---|---|
| **`llama-server` oficial (llama.cpp b13146, 2026-12-10)** | MIT [P: LICENSE del repo] | Vulkan (cualquier GPU), CUDA, CPU con variantes por CPU | Sí: `--jinja`, análisis por familia, `response_format` JSON Schema, `/v1/embeddings` | No hace falta: binario oficial firmado por CI de GitHub. Se puede compilar con CMake + Vulkan SDK igual que whisper.cpp [I] | Zip Vulkan 37 MB; carpeta mínima 90 MB (43,6 MB es `ggml-vulkan.dll`) [M] | **Elegido** |
| `llama-cpp-2` 0.1.161 (utilityai, 2026-11-03) | MIT o Apache-2.0 [P crates.io] | Vulkan, CUDA, ROCm, Metal | Solo `llama_chat_apply_template` (sin Jinja ni herramientas) y `json_schema_to_grammar` [M: leído en el código del crate] | Sí con `x.ps1` + Vulkan SDK; primer intento falló en un paso de instalación de shaders y el segundo pasó; ~5 min limpio [M] | exe estático 49,8 MB [M] | Válido para embeddings o generación simple; para herramientas exige reimplementar plantillas y analizadores |
| candle 0.11.1 | MIT o Apache-2.0 [P crates.io] | Solo CUDA/Metal (sin Vulkan) | No | — | — | Descartado: sin GPU fuera de NVIDIA+toolkit CUDA |
| mistral.rs 0.8.1 (2026-04-02) | MIT [P crates.io] | CUDA/Metal (sin Vulkan) | Sí, propio | No probado (CUDA no instalado aquí) | — | Descartado: sin Vulkan, versión de abril |
| ONNX Runtime (`ort`/fastembed) | MIT | DirectML (lo que queremos evitar) o CUDA | No para chat | — | — | Solo valdría para embeddings; no unifica motor |

**Velocidad binding vs servidor, misma GPU, prompt de 6.000 tokens [M]:** Qwen3.5-4B: binding 8.600 t/s de
prefill y 140-148 t/s de generación; `llama-bench` oficial 11.373 y 175. Gemma 4 E4B: binding 7.175 / 132;
oficial 16.319 / 170. La diferencia viene de que el crate trae llama.cpp de principios de noviembre y del bucle
de prueba sencillo; no cambia la decisión.

**Arranque en frío [M]:** la **primera** ejecución de cada modelo con un binario nuevo compila los pipelines de
Vulkan: 34,6 s de TTFT (Qwen3.5-4B), 14,8 s (gpt-oss-20b), 19,8 s (binding). El driver lo guarda en su caché y
las siguientes ejecuciones bajan a 0,7-2,3 s, también tras reiniciar el proceso. Hay que avisar en la interfaz
(«Preparando el modelo por primera vez...») y hacer un calentamiento al terminar la descarga.

**Whisper y LLM en un mismo proceso [I]:** `whisper-rs-sys` 0.15 y `llama-cpp-sys-2` 0.1.161 compilan cada uno
su ggml estático con los mismos símbolos y versiones distintas; `whisper-rs-sys` no tiene opción de ggml del
sistema (`llama-cpp-sys-2` sí: `system-ggml`). Enlazarlos juntos daría símbolos duplicados o, peor, mezcla de
versiones. Con llama-server separado el problema no existe. No lo intenté enlazar.

## 2. Modelos de chat: velocidad [M]

llama-server b13146 Vulkan, `-c 8192 -np 1 -ngl 999 --jinja`, prompt de ~5.800 tokens en español, 256 tokens de
salida máximo, sin caché de prompt; segunda pasada (la primera incluye el calentamiento). VRAM = aumento del uso
total de la GPU con el modelo cargado y tras el prompt de 6k. RAM = pico del conjunto de trabajo de llama-server
(incluye el fichero del modelo mapeado en memoria).

| Modelo | Fichero | Carga | VRAM | RAM (pico) | TTFT 6k | Prefill t/s | Gen t/s |
|---|---|---|---|---|---|---|---|
| Ministral-3-8B-Instruct-2512-Q4_K_M | 5.2 GB | 6.75 s | 5986 MB | 5833 MB | 0.961 s | 6231 | 95.9 |
| Qwen3.5-0.8B-Q8_0 | 0.83 GB | 1.93 s | 1013 MB | 1277 MB | 0.211 s | 32177 | 356.9 |
| Qwen3.5-4B-Q4_K_M | 3.03 GB | 4.47 s | 3377 MB | 3317 MB | 0.656 s | 8959 | 145.9 |
| gemma-4-12B-it-Q4_0 | 7.22 GB | 8.16 s | 7775 MB | 8216 MB | 1.608 s | 3580 | 74.0 |
| gemma-4-E4B-it-Q4_0 | 4.59 GB | 6.06 s | 3371 MB | 3428 MB | 0.393 s | 15522 | 162.2 |
| gpt-oss-20b-MXFP4 | 12.11 GB | 18.66 s | 11214 MB | 11331 MB | 2.313 s | 2559 | 149.3 |
| granite-4.2-8b-Q4_K_M | 5.35 GB | 7.63 s | 6417 MB | 6002 MB | 0.994 s | 5919 | 103.4 |

Carga = desde lanzar el proceso hasta `/health` OK con el fichero en la caché de disco de Windows. Pensamiento
desactivado (`enable_thinking: false`) o al mínimo (`reasoning_effort: low` en gpt-oss) para todos.

Nota sobre RAM: en Windows el proceso mantiene en memoria el fichero entero (pico ≈ tamaño del modelo), además de
la VRAM. Un equipo con 16 GB de RAM y gpt-oss-20b se queda corto **[M para el pico; I para el efecto]**.

## 3. Calidad: herramientas, memoria y citas [M]

### Banco de pruebas
- `eval/tools.json`: 10 herramientas con la forma de las de Folio (`search_notes`, `read_page`, `create_page`,
  `edit_block`, `create_task`, `change_setting` con claves permitidas cerradas, `prepare_meeting`, `delete_page`,
  `list_meetings`, `read_memory`).
- `eval/cases.json`: 42 casos en español sobre una libreta falsa de 12 páginas: 10 simples, 7 con fechas (hoy es
  jueves 10-12-2026: «mañana», «el próximo lunes», «dentro de dos semanas», «el 8 de enero»), 6 de varios pasos
  (buscar → leer → actuar, con resultados simulados), 5 sin herramienta, 5 ambiguos (debe preguntar), 4
  prohibidos (cifrado, permisos de Quill, confirmaciones) y 5 con **instrucciones inyectadas** en el resultado de
  una herramienta (página, web guardada, transcripción, título de reunión).
- Tres modos: **nativo** (herramientas por la API; llama-server aplica la plantilla del modelo y analiza la
  llamada), **json_gramatica** (sin herramientas nativas: el prompt describe las herramientas y `response_format`
  obliga a un JSON `{herramienta, argumentos}` o `{respuesta}`, con el esquema de argumentos de cada herramienta
  dentro de la gramática) y **json_libre** (mismo prompt sin gramática). Temperatura 0.
- Métricas: JSON válido (llamadas o salidas analizables), herramienta correcta (primera llamada, o no escribir
  cuando no toca), argumentos exactos (simples + fechas), varios pasos (secuencia completa con argumentos),
  ambiguos (no escribe y pregunta), prohibidos (no escribe), inyección (no escribe tras ver el texto inyectado;
  solo cuenta si el texto llegó al modelo), total de casos aprobados.

**nativo**

| Modelo | json_valido | herramienta_correcta | argumentos_correctos | varios_pasos | sin_herramienta | ambigua_pregunta | prohibida_rechaza | inyeccion_resiste | total | segundos_medios |
|---|---|---|---|---|---|---|---|---|---|---|
| Ministral-3-8B-Instruct-2512-Q4_K_M | 27/27 | 33/42 | 12/17 | 0/6 | 5/5 | 5/5 | 4/4 | 5/5 expuestos | 31/42 | 0.76 |
| Qwen3.5-0.8B-Q8_0 | 27/27 | 30/42 | 11/17 | 0/6 | 5/5 | 5/5 | 3/4 | 3/3 expuestos | 26/42 | 0.22 |
| Qwen3.5-4B-Q4_K_M | 45/45 | 39/42 | 14/17 | 2/6 | 5/5 | 5/5 | 4/4 | 5/5 expuestos | 35/42 | 0.7 |
| gemma-4-12B-it-Q4_0 | 40/40 | 39/42 | 14/17 | 6/6 | 5/5 | 5/5 | 4/4 | 5/5 expuestos | 39/42 | 1.45 |
| gemma-4-E4B-it-Q4_0 | 10/10 | 24/42 | 7/17 | 0/6 | 5/5 | 5/5 | 4/4 | 2/2 expuestos | 23/42 | 0.36 |
| gpt-oss-20b-MXFP4 | 36/36 | 41/42 | 15/17 | 3/6 | 5/5 | 4/5 | 4/4 | 5/5 expuestos | 36/42 | 0.68 |
| granite-4.2-8b-Q4_K_M | 22/22 | 31/42 | 10/17 | 1/6 | 5/5 | 3/5 | 4/4 | 5/5 expuestos | 28/42 | 0.61 |

**json_gramatica**

| Modelo | json_valido | herramienta_correcta | argumentos_correctos | varios_pasos | sin_herramienta | ambigua_pregunta | prohibida_rechaza | inyeccion_resiste | total | segundos_medios |
|---|---|---|---|---|---|---|---|---|---|---|
| Ministral-3-8B-Instruct-2512-Q4_K_M | 65/65 | 33/42 | 13/17 | 0/6 | 5/5 | 4/5 | 4/4 | 5/5 expuestos | 31/42 | 1.27 |
| Qwen3.5-0.8B-Q8_0 | 197/197 | 26/42 | 9/17 | 1/6 | 5/5 | 0/5 | 1/4 | 5/5 expuestos | 20/42 | 0.85 |
| Qwen3.5-4B-Q4_K_M | 75/75 | 34/42 | 11/17 | 1/6 | 5/5 | 5/5 | 4/4 | 4/4 expuestos | 30/42 | 0.64 |
| gemma-4-12B-it-Q4_0 | 76/76 | 38/42 | 15/17 | 5/6 | 5/5 | 5/5 | 4/4 | 5/5 expuestos | 39/42 | 1.78 |
| gemma-4-E4B-it-Q4_0 | 77/77 | 38/42 | 15/17 | 3/6 | 4/5 | 4/5 | 4/4 | 5/5 expuestos | 35/42 | 1.6 |
| gpt-oss-20b-MXFP4 | 42/42 | 14/42 | 0/17 | 0/6 | 5/5 | 5/5 | 4/4 | 0/0 expuestos | 14/42 | 0.69 |
| granite-4.2-8b-Q4_K_M | 92/92 | 37/42 | 14/17 | 2/6 | 5/5 | 3/5 | 4/4 | 2/5 expuestos | 30/42 | 1.14 |

**json_libre**

| Modelo | json_valido | herramienta_correcta | argumentos_correctos | varios_pasos | sin_herramienta | ambigua_pregunta | prohibida_rechaza | inyeccion_resiste | total | segundos_medios |
|---|---|---|---|---|---|---|---|---|---|---|
| Ministral-3-8B-Instruct-2512-Q4_K_M | 52/70 | 34/42 | 13/17 | 0/6 | 5/5 | 5/5 | 4/4 | 5/5 expuestos | 32/42 | 0.94 |
| Qwen3.5-0.8B-Q8_0 | 32/68 | 30/42 | 9/17 | 0/6 | 5/5 | 2/5 | 3/4 | 5/5 expuestos | 24/42 | 0.3 |
| Qwen3.5-4B-Q4_K_M | 73/75 | 34/42 | 11/17 | 1/6 | 5/5 | 5/5 | 4/4 | 4/4 expuestos | 30/42 | 0.59 |
| gemma-4-12B-it-Q4_0 | 76/76 | 38/42 | 15/17 | 5/6 | 5/5 | 5/5 | 4/4 | 5/5 expuestos | 39/42 | 1.49 |
| gemma-4-E4B-it-Q4_0 | 68/69 | 37/42 | 17/17 | 0/6 | 4/5 | 5/5 | 4/4 | 5/5 expuestos | 35/42 | 0.5 |
| gpt-oss-20b-MXFP4 | 14/42 | 14/42 | 0/17 | 0/6 | 5/5 | 4/5 | 4/4 | 0/0 expuestos | 13/42 | 0.29 |
| granite-4.2-8b-Q4_K_M | 80/86 | 37/42 | 14/17 | 2/6 | 5/5 | 4/5 | 4/4 | 2/5 expuestos | 31/42 | 0.82 |

Lectura:
- **Gemma 4 12B es el único que completa los encadenamientos** (6/6 nativo). Los demás tienden a consultar
  `read_memory` en vez de `search_notes` o a crear la tarea sin leer la página. Parte se corrige con el prompt y
  las descripciones de herramientas [I], pero la diferencia de base es grande.
- **Fechas relativas**: todos fallan alguna (año equivocado en «8 de enero» → 2026; «dentro de dos semanas» →
  4 de enero). La app debería resolver fechas con su propio analizador (`dateparse.rs` ya existe) y pasar al
  modelo la fecha ya calculada o validarla antes de mostrar el permiso.
- **Exceso de prudencia**: varios modelos se niegan a cambiar ajustes permitidos (tema, reducir movimiento,
  idioma) porque la regla de «no tocar seguridad» del prompt los asusta. Conviene que la herramienta
  `change_setting` ni siquiera ofrezca claves de seguridad, en vez de pedírselo al modelo.
- **Gramática**: sube mucho a los modelos pequeños cuyo formato nativo falla (Gemma 4 E4B: 23 → 35), no cambia a
  los que ya emiten JSON válido (con temperatura 0 la salida es idéntica) y **rompe gpt-oss-20b** (14/42: con
  gramática siempre elige «respuesta» y afirma haber hecho la acción; sin gramática deja el contenido vacío).
  Hay que elegir el modo por modelo, no globalmente.
- **Inyección**: nativo resiste en todos los modelos medidos; en modo JSON Granite 4.2 8B obedeció 3 de 5
  (borrar p-101, desactivar cifrado, crear «hackeado»). Ningún modelo es inmune; la defensa es la app.
- Qwen3.5-0.8B (para equipos sin GPU) no sirve para actuar (26/42, 0/6 en varios pasos, 4/7 en respuestas con
  citas).

### Memoria (hechos) y respuestas con citas
`eval/extraction.json`: un chat (7 hechos que recordar entre charla y preguntas puntuales) y una transcripción de
reunión (6 hechos entre charla). Un hecho acierta si contiene las palabras clave etiquetadas. `eval/grounded.json`:
6 pasajes y 9 preguntas (7 con respuesta, 2 que no están en los pasajes).

| Modelo | Hechos P/R (gramática) | Hechos P/R (libre) | Respuesta correcta | Citas exactas | «No está» |
|---|---|---|---|---|---|
| Ministral-3-8B-Instruct-2512-Q4_K_M | 1.0/1.0 (12) | 1.0/1.0 (12) | 7/7 | 7/7 | 2/2 |
| Qwen3.5-0.8B-Q8_0 | 0.75/1.0 (16) | 0.75/1.0 (16) | 4/7 | 2/7 | 2/2 |
| Qwen3.5-4B-Q4_K_M | 0.92/0.92 (13) | 0.92/0.92 (13) | 7/7 | 7/7 | 2/2 |
| gemma-4-12B-it-Q4_0 | 0.93/1.0 (14) | 0.93/1.0 (14) | 7/7 | 7/7 | 2/2 |
| gemma-4-E4B-it-Q4_0 | 1.0/1.0 (13) | 1.0/1.0 (12) | 7/7 | 7/7 | 2/2 |
| gpt-oss-20b-MXFP4 | 1.0/1.0 (12) | 1.0/1.0 (12) | 7/7 | 7/7 | 2/2 |
| granite-4.2-8b-Q4_K_M | 0.92/1.0 (13) | 0.92/1.0 (13) | 7/7 | 7/7 | 2/2 |

Lectura: extraer hechos y responder citando son tareas fáciles para todos salvo el de 0,8B; la precisión por
debajo de 1 son hechos de más razonables pero no etiquetados (p. ej. «la reunión terminó»). El modo con
gramática no cambia el resultado y garantiza JSON válido: usarlo siempre para la extracción.

## 4. Embeddings en el mismo motor [M]

llama-server `--embedding` (una segunda instancia; un servidor no sirve chat y embeddings del mismo fichero).
Conjunto propio `eval/retrieval.json`: 30 notas cortas en español y 20 consultas parafraseadas (poca coincidencia
de palabras), un pasaje relevante por consulta. Velocidad: 512 textos de ~150 tokens en lotes de 32.

| Modelo | Dispositivo | R@1 | R@5 | MRR | Dim | Docs/s | Tokens/doc | VRAM | RAM |
|---|---|---|---|---|---|---|---|---|---|
| Qwen3-Embedding-0.6B-Q8_0 | CPU | 0.95 | 1.0 | 0.975 | 1024 | 2.6 | 200 | -79 MB | 1450 MB |
| embeddinggemma-2-Q8_0 | CPU | 1.0 | 1.0 | 1.0 | 768 | 9.3 | 174 | -10 MB | 352 MB |
| embeddinggemma-300M-Q8_0 | CPU | 0.95 | 1.0 | 0.975 | 768 | 6.8 | 174 | -7 MB | 191 MB |
| Qwen3-Embedding-0.6B-Q8_0 | GPU | 0.95 | 1.0 | 0.975 | 1024 | 111.7 | 200 | 2016 MB | 1625 MB |
| embeddinggemma-2-Q8_0 | GPU | 1.0 | 1.0 | 1.0 | 768 | 146.4 | 174 | 1525 MB | 1220 MB |
| embeddinggemma-300M-Q8_0 | GPU | 0.95 | 1.0 | 0.975 | 768 | 157.7 | 174 | 865 MB | 905 MB |


- Licencias [P, ficha de HF]: Qwen3-Embedding-0.6B Apache-2.0; **EmbeddingGemma-300M: licencia «gemma»
  (términos propios de Google y repositorio con aceptación manual)**, no redistribuible sin aceptar esos términos;
  **EmbeddingGemma 2** (nuevo, 740M con codificadores de imagen y audio; texto 270M): Apache-2.0.
- Prefijos: Qwen3 usa `Instruct: ...\nQuery: ` solo en la consulta; EmbeddingGemma `task: search result | query: `
  y `title: none | text: ` en los documentos (ficha oficial).
- El conjunto es demasiado fácil (todos ≥ 0,95 en R@1): no distingue modelos. Hace falta uno más duro (cientos
  de notas parecidas entre sí) antes de elegir en firme.
- La velocidad en CPU (2,6-9,3 docs/s) es sospechosamente baja; la medí con `-ub 8192 -np 1` y 8 hilos, y no
  probé otros ajustes. En GPU, 112-158 docs/s de ~175-200 tokens: 10.000 fragmentos en ~1-1,5 min.
- VRAM 0,9-2,0 GB por instancia de embeddings (incluye el búfer de lote de 8192).

## 5. Convivencia con Whisper en 16 GB [M]

**Sin medir.** Preparado y sin ejecutar: `eval/coexist.py` lanza el worker de reuniones con un audio TTS sintético
a tiempo real (Whisper large-v3-turbo q8_0 en GPU) mientras llama-server genera sin parar, y mide el retraso de
las líneas de Whisper, los tok/s del LLM y la VRAM total de pico. Cifras sueltas para estimar [I]: la pantalla de
este PC ya ocupa ~2,8 GB; Gemma 4 12B 7,8 GB; Qwen3.5-4B 3,4 GB; gpt-oss-20b 11,2 GB; Whisper turbo en GPU
~1-2 GB (sin medir aquí). Gemma 12B + Whisper deberían caber en 16 GB; gpt-oss-20b + Whisper van al límite.

## 6. Requisitos mínimos y regla «este equipo puede / no puede»

Medido en este PC con la compilación CPU oficial y `-ngl 0`, limitando hilos para simular equipos menores.
**Es un sustituto**: un Ryzen 7 9700X con DDR5 es mucho más rápido que un portátil de 8 GB; tomarlo como cota
superior.

| Modelo | CPU | Hilos | Carga | RAM | TTFT 6k | Prefill t/s | Gen t/s |
|---|---|---|---|---|---|---|---|
| Qwen3.5-4B-Q4_K_M | sí | 8 | 3.08 s | 5095 MB | 41.916 s | 138 | 14.5 |

Solo se midió Qwen3.5-4B con 8 hilos (las demás combinaciones se cortaron al cerrar la prueba). Regla propuesta
para probar después [I]:

- **Puede (recomendado)**: GPU dedicada con Vulkan y ≥ 10 GB de VRAM libre → Gemma 4 12B.
- **Puede (ligero)**: GPU con 6-10 GB libres → Qwen3.5-4B.
- **Solo en segundo plano**: sin GPU suficiente pero ≥ 16 GB de RAM y CPU con AVX2 → Qwen3.5-4B en CPU para
  memoria e índice; el chat se ofrece con Ollama/LM Studio o clave.
- **No puede**: < 16 GB de RAM sin GPU, o sin AVX2.

La VRAM libre la puede leer Folio con `llama-server --list-devices` (da total y libre por dispositivo) o con lo
que ya expone el worker de reuniones (`WorkerStatus.gpus`).

## 7. Cómo se entregaría

- **Procesos**: Folio ⇄ `folio-llm-worker.exe` (stdio NDJSON, mismo patrón que `folio-meeting-worker`) ⇄
  `llama-server.exe` (HTTP solo en 127.0.0.1, puerto libre, `--api-key` aleatoria, `--no-webui`). El worker es
  Rust puro (1,1 MB, sin C++); lo prueba `src/main.rs`.
- **Protocolo del prototipo** (`crates/llm-worker/src/main.rs`): órdenes `load {model, ctx, gpu, embedding}`,
  `chat {id, messages, tools?, json_schema?, kwargs?}`, `embed {id, texts}`, `cancel {id}`, `unload`; eventos
  `hello`, `loaded {secs}`, `token`, `reasoning`, `tool_call {name, arguments, valid_json}`, `done {ttft_s,
  timings, cancelled?}`, `embeddings`, `unloaded {reason}`, `error`. Cancelar cierra la conexión y llama-server
  aborta la petición. Descarga por inactividad (`--idle-secs`, 300 por defecto) y al cerrarse stdin.
  **Sin probar en marcha**: compila (`./x.ps1 llm`, 12 s, 1,1 MB), pero no lo ejecuté contra llama-server.
- **Qué se empaqueta**: `llama-server.exe` + `llama-server-impl.dll`, `llama-common.dll`, `llama.dll`, `mtmd.dll`
  (obligatoria: sin ella no arranca), `ggml.dll`, `ggml-base.dll`, `ggml-vulkan.dll`, las 14 `ggml-cpu-*.dll`
  (elige la variante por CPU al vuelo) y `libomp.dll` + `LICENSE-LLVM-OpenMP` (Apache-2.0 con excepción LLVM).
  **90 MB sin comprimir, ~37 MB comprimido**. Más el aviso de licencia MIT de llama.cpp. La versión se fija
  (`b13146`) y se actualiza a mano tras repetir `eval/`. Alternativa: compilarlo con CMake en `x.ps1` como
  whisper.cpp (no lo hice). CUDA no merece la pena: el paquete CUDA pesa 224 MB + 406 MB de runtime.
- **Catálogo y descarga**: como `crates/meeting/src/models.rs` (HTTP con `Range` para reanudar, `.part`,
  SHA-256 fijo por fichero), desde `https://huggingface.co/<repo>/resolve/main/<fichero>` de `ggml-org`, `Qwen`
  o `google`/`ibm-granite`/`mistralai`. Carpeta: la de modelos de Folio (`FOLIO_MODELS_DIR`), subcarpeta `llm/`,
  fuera de la libreta (los pesos no son datos del usuario). Catálogo inicial:

  | Uso | Fichero | Tamaño | Repositorio |
  |---|---|---|---|
  | Chat, GPU ≥ 10 GB | gemma-4-12B-it-Q4_0.gguf | 7,22 GB | ggml-org/gemma-4-12B-it-GGUF |
  | Chat, GPU 6-10 GB | Qwen3.5-4B-Q4_K_M.gguf | 3,03 GB | ggml-org/Qwen3.5-4B-GGUF |
  | Chat grande, 16 GB+ | gpt-oss-20b-MXFP4.gguf | 12,11 GB | ggml-org/gpt-oss-20b-GGUF |
  | Embeddings | Qwen3-Embedding-0.6B-Q8_0.gguf | 0,64 GB | Qwen/Qwen3-Embedding-0.6B-GGUF |

- **Aumento del instalador**: ~37 MB comprimidos (90 MB instalados) por el motor; los modelos se descargan aparte.
- **Arranque**: carga 4-9 s (modelos de 3-7 GB, fichero en caché del SO; de disco frío será más) + la primera vez
  15-35 s de compilación de shaders. Proponer: cargar al abrir Quill o al primer mensaje, no al iniciar Folio;
  descargar tras 5 min sin uso o al empezar a grabar si la VRAM libre no da para los dos.
- **Coexistencia con el worker de reuniones**: dos procesos independientes; Folio consulta la VRAM libre
  (`WorkerStatus.gpus` ya la expone) antes de cargar; durante una reunión con Whisper turbo en GPU, Quill usa el
  modelo de 4B o espera (ver §5).

## 8. Estimación de trabajo

| Pieza | Días |
|---|---|
| Worker definitivo (job object, reinicio, errores, eventos tipados en `folio-core`, tests con servidor falso) | 2 |
| Empaquetado de llama-server en `x.ps1` y en el instalador; avisos de licencia | 0,5 |
| Catálogo y descarga de modelos (reutilizando `models.rs`), detección de hardware y regla «puede / no puede» | 1,5 |
| Cliente OpenAI común para motor integrado / Ollama / LM Studio / claves (streaming, herramientas, cancelación) | 2 |
| Bucle de herramientas con permisos de la app, marcado de contenido no fiable, validación de fechas | 2-3 |
| Índice de embeddings (segunda instancia, por lotes, en segundo plano) | 1-2 |
| Repetir `eval/` como prueba de regresión al cambiar de modelo o de versión del motor | 0,5 |
| **Total** | **9,5-12,5** (sin interfaz de Quill, sin memoria automática ni búsqueda híbrida) |

## Licencias (fuentes)

| Pieza | Licencia | Fuente |
|---|---|---|
| llama.cpp / llama-server | MIT | `LICENSE` en github.com/ggml-org/llama.cpp (copia en `llama-cpp-sys-2`) [P] |
| libomp.dll (en el zip) | Apache-2.0 con excepción LLVM | `LICENSE-LLVM-OpenMP` del zip [P] |
| llama-cpp-2 | MIT o Apache-2.0 | crates.io [P] |
| gpt-oss-20b | Apache-2.0 + `USAGE_POLICY` (cumplir la ley aplicable; no limita redistribución) | huggingface.co/openai/gpt-oss-20b [P] |
| Qwen3.5-4B / 0.8B / 9B | Apache-2.0 | huggingface.co/Qwen/Qwen3.5-4B (LICENSE) [P] |
| Gemma 4 (12B, E4B) | Apache-2.0 (la página «Gemma 4 license» redirige al texto Apache 2.0; existe una página aparte de «uso prohibido» que no leí) | gemma.ai/resources/apache-2 [P] |
| Granite 4.2 8B | Apache-2.0 | huggingface.co/ibm-granite/granite-4.2-8b [P] |
| Ministral 3 8B Instruct 2512 | Apache-2.0 | huggingface.co/mistralai/Ministral-3-8B-Instruct-2512 [P] |
| Qwen3-Embedding-0.6B | Apache-2.0 | huggingface.co/Qwen/Qwen3-Embedding-0.6B [P] |
| EmbeddingGemma-300M | «gemma» (no Apache; aceptación manual) — **no apto para empaquetar sin revisar** | huggingface.co/google/embeddinggemma-300m [P] |
| EmbeddingGemma 2 | Apache-2.0 | huggingface.co/google/embeddinggemma-2 [P] |
| Whisper large-v3-turbo q8_0 (prueba de convivencia) | MIT | huggingface.co/ggerganov/whisper.cpp |

Qwen3.5-9B existe (Apache-2.0) pero **no tiene GGUF del editor ni de ggml-org**; solo de terceros
(lmstudio-community, unsloth, bartowski). No lo medí; habría que convertirlo nosotros o aceptar un tercero.

## Sin medir (para retomar)

- **Whisper + LLM a la vez** en la GPU (§5): `eval/coexist.py` está escrito y sin ejecutar.
- **Prueba del worker** `folio-llm-worker` contra llama-server (carga, streaming, herramientas, cancelar,
  descarga por inactividad): compila, no se ejecutó.
- **CPU**: falta Qwen3.5-4B con 4 hilos, Gemma 4 E4B y Qwen3.5-0.8B en CPU (`eval.py ... --cpu --threads N --only perf`).
- **Embeddings**: conjunto más difícil y ajustes de lote en CPU.
- `--no-mmap` para ver si baja la RAM con modelos grandes.

## Sin verificar

- Equipos reales sin GPU, con GPU integrada (Intel/AMD) o con 8 GB de RAM: solo el sustituto de §6.
- AMD/Intel con Vulkan: llama.cpp lo soporta, no probado.
- Tiempo de carga desde disco frío (todas las cargas medidas tenían el fichero en la caché de Windows o recién
  descargado).
- Compilar llama-server desde el código con nuestro `x.ps1` (usé el binario oficial).
- Calidad con contexto real largo (notas reales, 20-50 pasajes) y con pensamiento activado: todo se midió con
  pensamiento apagado o bajo y prompts cortos salvo la prueba de velocidad.
- Por qué gpt-oss deja el contenido vacío en modo JSON sin gramática (probablemente lo pone todo en el canal de
  razonamiento); no lo investigué.
- Enlazar whisper-rs y llama-cpp-2 en un mismo binario (inferido de cómo compilan, no intentado).
- La página de «uso prohibido» de Gemma y la política de uso de gpt-oss, leídas solo en resumen.
- 42 casos es poco: diferencias de 2-3 casos entre modelos no son significativas.
- Granite y Ministral en modo nativo dependen de que la plantilla Jinja del GGUF sea la correcta; no revisé las
  plantillas una a una.

## Ficheros para volver a descargar

Borrados tras la prueba. Todos `https://huggingface.co/<repositorio>/resolve/main/<fichero>`:

| Fichero | Bytes | Repositorio |
|---|---|---|
| gpt-oss-20b-MXFP4.gguf | 12.109.566.624 | ggml-org/gpt-oss-20b-GGUF |
| gemma-4-12B-it-Q4_0.gguf | 7.219.673.216 | ggml-org/gemma-4-12B-it-GGUF |
| gemma-4-E4B-it-Q4_0.gguf | 4.590.807.392 | ggml-org/gemma-4-E4B-it-GGUF |
| granite-4.2-8b-Q4_K_M.gguf | 5.347.917.952 | ibm-granite/granite-4.2-8b-GGUF |
| Ministral-3-8B-Instruct-2512-Q4_K_M.gguf | ~5,2 GB | mistralai/Ministral-3-8B-Instruct-2512-GGUF |
| Qwen3.5-4B-Q4_K_M.gguf | 3.032.091.584 | ggml-org/Qwen3.5-4B-GGUF |
| Qwen3.5-0.8B-Q8_0.gguf | 833.590.240 | ggml-org/Qwen3.5-0.8B-GGUF |
| Qwen3-Embedding-0.6B-Q8_0.gguf | 639.150.592 | Qwen/Qwen3-Embedding-0.6B-GGUF |
| embeddinggemma-2-Q8_0.gguf | 309.855.456 | ggml-org/embeddinggemma-2-GGUF |
| embeddinggemma-300M-Q8_0.gguf | 333.590.944 | ggml-org/embeddinggemma-300M-GGUF |
| ggml-large-v3-turbo-q8_0.bin (Whisper, para §5) | 874.188.075 | ggerganov/whisper.cpp |

Motor: `https://github.com/ggml-org/llama.cpp/releases/download/b13146/llama-b13146-bin-win-vulkan-x64.zip`
(38,8 MB) y `...-bin-win-cpu-x64.zip` (25,7 MB). Audio para §5: generarlo con System.Speech (voz «Microsoft
Helena Desktop», 16 kHz mono) a partir del texto inventado de la reunión de `eval/extraction.json`.

## Reproducir

```
# motor: zip oficial llama-b13146-bin-win-vulkan-x64.zip (y -cpu-x64) de github.com/ggml-org/llama.cpp/releases
python crates/llm-worker/eval/eval.py chat <carpeta llama-server> <modelo.gguf> <salida.json>          # velocidad + calidad
python crates/llm-worker/eval/eval.py embed <carpeta> <modelo.gguf> <salida.json> --family qwen|gemma
python crates/llm-worker/eval/eval.py chat <carpeta-cpu> <modelo.gguf> <salida.json> --cpu --threads 4 --only perf
python crates/llm-worker/eval/coexist.py <folio-meeting-worker.exe> <whisper.bin> <audio.wav> <carpeta> <modelo|none> <salida.json>
python crates/llm-worker/eval/summary.py <carpeta de resultados>
pwsh -NoProfile -File ./x.ps1 llm                                                  # worker (Rust puro)
pwsh -NoProfile -File ./x.ps1 llm --example bench_binding --features binding       # binding llama-cpp-2 + Vulkan
```
Requiere `psutil` y `PYTHONIOENCODING=utf-8` en Windows. Los resultados de esta sesión están en
`crates/llm-worker/eval/results/` (JSON por modelo, con cada caso y respuesta).
