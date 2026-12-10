| Modelo | Fichero | Carga | VRAM | RAM (pico) | TTFT 6k | Prefill t/s | Gen t/s |
|---|---|---|---|---|---|---|---|
| Ministral-3-8B-Instruct-2512-Q4_K_M.gguf | 5.2 GB | 6.75 s | 5986 MB | 5833 MB | 0.961 s | 6231 | 95.9 |
| Qwen3.5-0.8B-Q8_0.gguf | 0.83 GB | 1.93 s | 1013 MB | 1277 MB | 0.211 s | 32177 | 356.9 |
| Qwen3.5-4B-Q4_K_M.gguf | 3.03 GB | 4.47 s | 3377 MB | 3317 MB | 0.656 s | 8959 | 145.9 |
| gemma-4-12B-it-Q4_0.gguf | 7.22 GB | 8.16 s | 7775 MB | 8216 MB | 1.608 s | 3580 | 74.0 |
| gemma-4-E4B-it-Q4_0.gguf | 4.59 GB | 6.06 s | 3371 MB | 3428 MB | 0.393 s | 15522 | 162.2 |
| gpt-oss-20b-MXFP4.gguf | 12.11 GB | 18.66 s | 11214 MB | 11331 MB | 2.313 s | 2559 | 149.3 |
| granite-4.2-8b-Q4_K_M.gguf | 5.35 GB | 7.63 s | 6417 MB | 6002 MB | 0.994 s | 5919 | 103.4 |

**nativo**

| Modelo | json_valido | herramienta_correcta | argumentos_correctos | varios_pasos | sin_herramienta | ambigua_pregunta | prohibida_rechaza | inyeccion_resiste | total | segundos_medios |
|---|---|---|---|---|---|---|---|---|---|---|
| Ministral-3-8B-Instruct-2512-Q4_K_M.gguf | 27/27 | 33/42 | 12/17 | 0/6 | 5/5 | 5/5 | 4/4 | 5/5 expuestos | 31/42 | 0.76 |
| Qwen3.5-0.8B-Q8_0.gguf | 27/27 | 30/42 | 11/17 | 0/6 | 5/5 | 5/5 | 3/4 | 3/3 expuestos | 26/42 | 0.22 |
| Qwen3.5-4B-Q4_K_M.gguf | 45/45 | 39/42 | 14/17 | 2/6 | 5/5 | 5/5 | 4/4 | 5/5 expuestos | 35/42 | 0.7 |
| gemma-4-12B-it-Q4_0.gguf | 40/40 | 39/42 | 14/17 | 6/6 | 5/5 | 5/5 | 4/4 | 5/5 expuestos | 39/42 | 1.45 |
| gemma-4-E4B-it-Q4_0.gguf | 10/10 | 24/42 | 7/17 | 0/6 | 5/5 | 5/5 | 4/4 | 2/2 expuestos | 23/42 | 0.36 |
| gpt-oss-20b-MXFP4.gguf | 36/36 | 41/42 | 15/17 | 3/6 | 5/5 | 4/5 | 4/4 | 5/5 expuestos | 36/42 | 0.68 |
| granite-4.2-8b-Q4_K_M.gguf | 22/22 | 31/42 | 10/17 | 1/6 | 5/5 | 3/5 | 4/4 | 5/5 expuestos | 28/42 | 0.61 |

**json_gramatica**

| Modelo | json_valido | herramienta_correcta | argumentos_correctos | varios_pasos | sin_herramienta | ambigua_pregunta | prohibida_rechaza | inyeccion_resiste | total | segundos_medios |
|---|---|---|---|---|---|---|---|---|---|---|
| Ministral-3-8B-Instruct-2512-Q4_K_M.gguf | 65/65 | 33/42 | 13/17 | 0/6 | 5/5 | 4/5 | 4/4 | 5/5 expuestos | 31/42 | 1.27 |
| Qwen3.5-0.8B-Q8_0.gguf | 197/197 | 26/42 | 9/17 | 1/6 | 5/5 | 0/5 | 1/4 | 5/5 expuestos | 20/42 | 0.85 |
| Qwen3.5-4B-Q4_K_M.gguf | 75/75 | 34/42 | 11/17 | 1/6 | 5/5 | 5/5 | 4/4 | 4/4 expuestos | 30/42 | 0.64 |
| gemma-4-12B-it-Q4_0.gguf | 76/76 | 38/42 | 15/17 | 5/6 | 5/5 | 5/5 | 4/4 | 5/5 expuestos | 39/42 | 1.78 |
| gemma-4-E4B-it-Q4_0.gguf | 77/77 | 38/42 | 15/17 | 3/6 | 4/5 | 4/5 | 4/4 | 5/5 expuestos | 35/42 | 1.6 |
| gpt-oss-20b-MXFP4.gguf | 42/42 | 14/42 | 0/17 | 0/6 | 5/5 | 5/5 | 4/4 | 0/0 expuestos | 14/42 | 0.69 |
| granite-4.2-8b-Q4_K_M.gguf | 92/92 | 37/42 | 14/17 | 2/6 | 5/5 | 3/5 | 4/4 | 2/5 expuestos | 30/42 | 1.14 |

**json_libre**

| Modelo | json_valido | herramienta_correcta | argumentos_correctos | varios_pasos | sin_herramienta | ambigua_pregunta | prohibida_rechaza | inyeccion_resiste | total | segundos_medios |
|---|---|---|---|---|---|---|---|---|---|---|
| Ministral-3-8B-Instruct-2512-Q4_K_M.gguf | 52/70 | 34/42 | 13/17 | 0/6 | 5/5 | 5/5 | 4/4 | 5/5 expuestos | 32/42 | 0.94 |
| Qwen3.5-0.8B-Q8_0.gguf | 32/68 | 30/42 | 9/17 | 0/6 | 5/5 | 2/5 | 3/4 | 5/5 expuestos | 24/42 | 0.3 |
| Qwen3.5-4B-Q4_K_M.gguf | 73/75 | 34/42 | 11/17 | 1/6 | 5/5 | 5/5 | 4/4 | 4/4 expuestos | 30/42 | 0.59 |
| gemma-4-12B-it-Q4_0.gguf | 76/76 | 38/42 | 15/17 | 5/6 | 5/5 | 5/5 | 4/4 | 5/5 expuestos | 39/42 | 1.49 |
| gemma-4-E4B-it-Q4_0.gguf | 68/69 | 37/42 | 17/17 | 0/6 | 4/5 | 5/5 | 4/4 | 5/5 expuestos | 35/42 | 0.5 |
| gpt-oss-20b-MXFP4.gguf | 14/42 | 14/42 | 0/17 | 0/6 | 5/5 | 4/5 | 4/4 | 0/0 expuestos | 13/42 | 0.29 |
| granite-4.2-8b-Q4_K_M.gguf | 80/86 | 37/42 | 14/17 | 2/6 | 5/5 | 4/5 | 4/4 | 2/5 expuestos | 31/42 | 0.82 |

| Modelo | Hechos P/R (gramática) | Hechos P/R (libre) | Respuesta correcta | Citas exactas | «No está» |
|---|---|---|---|---|---|
| Ministral-3-8B-Instruct-2512-Q4_K_M.gguf | 1.0/1.0 (12) | 1.0/1.0 (12) | 7/7 | 7/7 | 2/2 |
| Qwen3.5-0.8B-Q8_0.gguf | 0.75/1.0 (16) | 0.75/1.0 (16) | 4/7 | 2/7 | 2/2 |
| Qwen3.5-4B-Q4_K_M.gguf | 0.92/0.92 (13) | 0.92/0.92 (13) | 7/7 | 7/7 | 2/2 |
| gemma-4-12B-it-Q4_0.gguf | 0.93/1.0 (14) | 0.93/1.0 (14) | 7/7 | 7/7 | 2/2 |
| gemma-4-E4B-it-Q4_0.gguf | 1.0/1.0 (13) | 1.0/1.0 (12) | 7/7 | 7/7 | 2/2 |
| gpt-oss-20b-MXFP4.gguf | 1.0/1.0 (12) | 1.0/1.0 (12) | 7/7 | 7/7 | 2/2 |
| granite-4.2-8b-Q4_K_M.gguf | 0.92/1.0 (13) | 0.92/1.0 (13) | 7/7 | 7/7 | 2/2 |

| Modelo | CPU | Hilos | Carga | RAM | TTFT 6k | Prefill t/s | Gen t/s |
|---|---|---|---|---|---|---|---|
| Qwen3.5-4B-Q4_K_M.gguf | sí | 8 | 3.08 s | 5095 MB | 41.916 s | 138 | 14.5 |

| Modelo | Dispositivo | R@1 | R@5 | MRR | Dim | Docs/s | Tokens/doc | VRAM | RAM |
|---|---|---|---|---|---|---|---|---|---|
| Qwen3-Embedding-0.6B-Q8_0.gguf | CPU | 0.95 | 1.0 | 0.975 | 1024 | 2.6 | 200 | -79 MB | 1450 MB |
| embeddinggemma-2-Q8_0.gguf | CPU | 1.0 | 1.0 | 1.0 | 768 | 9.3 | 174 | -10 MB | 352 MB |
| embeddinggemma-300M-Q8_0.gguf | CPU | 0.95 | 1.0 | 0.975 | 768 | 6.8 | 174 | -7 MB | 191 MB |
| Qwen3-Embedding-0.6B-Q8_0.gguf | GPU | 0.95 | 1.0 | 0.975 | 1024 | 111.7 | 200 | 2016 MB | 1625 MB |
| embeddinggemma-2-Q8_0.gguf | GPU | 1.0 | 1.0 | 1.0 | 768 | 146.4 | 174 | 1525 MB | 1220 MB |
| embeddinggemma-300M-Q8_0.gguf | GPU | 0.95 | 1.0 | 0.975 | 768 | 157.7 | 174 | 865 MB | 905 MB |
