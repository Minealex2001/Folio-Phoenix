# Investigación para diseñar Quill (2026-12-10)

Alcance: solo hechos y fuentes; no se propone arquitectura. Las consultas web fueron genéricas (sin nombre del dueño, del producto ni contenido de notas). Leyenda: **[P]** = verificado en fuente primaria (documentación oficial, repositorio, blog del fabricante, ficha del modelo) leída en esta sesión; **[S]** = fuente secundaria (prensa, blogs, resúmenes de buscador); **[I]** = inferencia mía. Muchos fetches pasan por un modelo pequeño que resume la página: donde cito una cifra o un nombre, vino de ese resumen y no de una lectura literal.

## Resumen: lo que más afecta al diseño

1. **«OpenAI dots» existe y es el referente correcto.** Se anunció el 2026-09-29 (DevDay). Son agentes siempre activos, cada uno con su ordenador y navegador en la nube, +4.000 apps, mensajes por ChatGPT/Slack/Teams, «investigación proactiva» en segundo plano con acceso de solo lectura, reglas personalizadas (permitir / pedir aprobación / bloquear) y un revisor automático de acciones. Es 100 % nube y sin API anunciada: sirve de referencia de producto, no de arquitectura copiable para una app local.
2. **OpenClaw es el referente técnico de «siempre activo» y de memoria en ficheros.** Un único proceso Gateway (daemon) con planificador propio; la memoria son ficheros Markdown (`MEMORY.md`, notas diarias, `USER.md`) más un índice híbrido; una pasada de fondo («dreaming») promueve notas diarias a memoria a largo plazo. Dato muy relevante: en la documentación actual el «heartbeat» de 30 min **está retirado** y sustituido por trabajos programados normales (cron) y vigilantes por condición/evento.
3. **Lo que OpenClaw enseña por mal ejemplo es seguridad**: marketplace de skills con cientos de skills maliciosos, CVEs de ejecución remota y decenas de miles de instancias expuestas (cifras de fuentes secundarias, muy dispares). Para Quill: sin skills de terceros ejecutables, nada expuesto en red, herramientas con lista cerrada.
4. **La memoria automática en productos reales converge en lo mismo**: extracción de hechos sueltos durante el chat (o en tarea de fondo), lista visible y editable por el usuario, interruptor de apagado y modo «temporal» que no memoriza. ChatGPT, Claude, Gemini y Notion lo hacen así; Notion **no** memoriza a partir de páginas, solo de chats (lo que Quill quiere hacer sí es distinto: notas + chats + reuniones).
5. **Búsqueda híbrida local a 1.000-50.000 páginas es viable sin infraestructura pesada**: FTS5 (BM25) + embeddings en la misma SQLite + fusión RRF (k≈60). A esa escala la búsqueda de fuerza bruta de `sqlite-vec` basta. Es práctica de blogs, no un benchmark.
6. **`sqlite-vec` es MIT y revivió en 2026** (v0.1.7 el 2026-03-17, estable v0.1.9 el 2026-03-31, alfa 0.1.10 con índices ANN el 2026-05-18), pero sigue siendo 0.x; SQLite prepara su propia extensión `vec1` (v0.7 en julio 2026). No verifiqué binarios para Windows.
7. **Embeddings locales**: Qwen3-Embedding-0.6B (Apache-2.0, 1024 dim, 32K contexto, MTEB multilingüe 64,33) y EmbeddingGemma-300M (licencia Gemma, no OSI; 768 dim con Matryoshka, 2K contexto, MTEB multilingüe 61,15). En Rust, `fastembed` 7.8.2 (Apache-2.0, `ort` + DirectML opcional en Windows; Qwen3 vía candle).
8. **Proveedor único en Rust**: `genai` 0.7.7 (MIT o Apache-2.0; OpenAI, Anthropic, Gemini, Ollama, etc.), `rig-core` 0.47.2 (MIT; además trae agentes, herramientas y almacenes vectoriales), `async-openai` 0.43.0 (MIT; cualquier endpoint compatible OpenAI), `ollama-rs` 0.3.7 (licencia «no estándar» según crates.io: revisar). Todas muy activas (publicadas entre 2026-11-01 y 2026-12-09).
9. **Tool calling local es utilizable pero desigual**: Ollama soporta streaming con herramientas y varias llamadas por turno; llama-server exige `--jinja`, las llamadas paralelas vienen desactivadas por defecto y la cuantización agresiva del KV las degrada; LM Studio tiene modo «nativo» y modo «por defecto» (prompt inyectado, calidad variable). Los modelos recomendados en blogs para 16-24 GB varían mucho (gpt-oss-20b es el más repetido para 16 GB).
10. **Detectar una llamada en Windows sin admin es posible con señales documentadas**, pero ninguna sola basta: micrófono en uso por una app concreta (WASAPI `IAudioSessionManager2` o claves `ConsentStore\microphone`), más proceso/ventana y calendario. Los productos que lo documentan (Hedy, Jamie, Heizen, OpenWhispr) combinan micrófono sostenido + app reconocida + calendario, **preguntan antes de grabar** y ofrecen «ignorar esta app».
11. **Toast con botones desde app sin empaquetar**: exige AUMID y acceso directo en el menú Inicio con ese AUMID; para que los botones funcionen con la app cerrada hace falta un activador COM (CLSID en el acceso directo). Con solo acceso directo (sin COM) se pierden entradas de texto y activación en proceso. Los crates Rust que encontré no documentan claramente la activación COM con la app cerrada.
12. **Prompt injection sigue sin resolverse** (consenso 2026). Marcos prácticos: «lethal trifecta» (datos privados + contenido no fiable + salida al exterior) y la «Regla de dos» de Meta (añade cambio de estado externo). Quill leerá notas, páginas web y transcripciones de reuniones (contenido no fiable) y escribirá en la libreta: hay que decidir qué combinaciones se prohíben.
13. **UE**: las obligaciones de transparencia del art. 50 del Reglamento de IA son exigibles desde 2026-08-02 (el retraso del «Digital Omnibus» afectó a alto riesgo, no al art. 50). Grabar a terceros en una reunión exige informar a los participantes; no verifiqué guías de la EDPB ni derecho nacional español.

---

## 1. OpenClaw

### Qué es hoy
- Proyecto de código abierto, licencia MIT, «Gateway» autoalojado que conecta apps de chat (Discord, Signal, Slack, Telegram, WhatsApp...) con agentes de IA. **[P]** https://docs.openclaw.ai (leído 2026-12-10).
- Historial: Warelay → CLAWDIS → Clawdbot → Moltbot → OpenClaw (rebautizado hacia 2026-01-30 tras una petición de marca de Anthropic); su creador, Peter Steinberger, anunció en febrero de 2026 que pasaba a OpenAI y que el proyecto iría a una fundación independiente. Cifras de estrellas y detalles de gobernanza discrepan entre fuentes. **[S]** https://techcrunch.com/2026/01/30/openclaws-ai-assistants-are-now-building-their-own-social-network ; https://simonwillison.net/2026/may/16/openclaw-names ; https://docs.openclaw.ai/start/lore

### Cómo logra «siempre activo»
- **Modelo de procesos**: un único Gateway de larga vida por equipo, escucha WebSocket por defecto en `127.0.0.1:18789`; clientes (app de macOS, CLI, web) y «nodos» se conectan a él; valida tramas con JSON Schema; emite eventos (`agent`, `chat`, `presence`, `health`, `heartbeat`, `cron`). Para reinicio automático lo supervisan launchd o systemd (la página de arquitectura no menciona servicio de Windows). **[P]** https://docs.openclaw.ai/concepts/architecture
- **Planificador**: `GatewayScheduler` con deadlines duraderos que se reconstruyen al arrancar. **[P]** misma página.
- **Heartbeat**: la página actual dice que el sistema de heartbeat **está retirado**; sus monitores son ahora trabajos de automatización normales. Un trabajo «Proactive check» viene desactivado por defecto y, activado, corre cada 30 min; `HEARTBEAT.md` ya no se lee en ejecución (`openclaw doctor --fix` lo migra). Existen `activeHours` (ventana horaria) e `idleOnly` (cede prioridad al trabajo en primer plano); si no hay nada que decir el trabajo devuelve `NO_REPLY` sin pedir una respuesta final extra al modelo. **[P]** https://docs.openclaw.ai/gateway/heartbeat
- **Qué dispara acciones proactivas**: horario/cron, eventos manuales (`openclaw system event`), fin de procesos en segundo plano, webhooks HTTP autenticados (`POST /hooks/<name>`), disparadores de Gmail por Pub/Sub, y «standing intents» (trabajo condicionado a eventos, alternativa al reloj). Los trabajos pueden correr en sesión principal, actual, aislada o personalizada; la carga puede ser un turno de agente, un comando o un script; con historial persistente. **[P]** https://docs.openclaw.ai/automation/cron-jobs

### Memoria
- Markdown en el espacio de trabajo del agente (por defecto `~/.openclaw/workspace`); «no hay estado oculto». **[P]** https://docs.openclaw.ai/concepts/memory
  - `USER.md` (preferencias estables; si una preferencia cambia se **reemplaza** la entrada, no se contradice), `MEMORY.md` (hechos a largo plazo, se inyecta al empezar sesión con tope; si se pasa, la copia inyectada se trunca), `memory/AAAA-MM-DD.md` (notas diarias; se indexan pero no se inyectan cada turno), `DREAMS.md` (resúmenes del «dreaming» para revisión humana).
- **Cuándo se escribe**: a petición del usuario; el agente tiene instrucción de anotar hechos duraderos mientras trabaja; un barrido de «dreaming» en segundo plano promueve elementos cualificados de las notas diarias a `MEMORY.md`; y **antes de cada compactación de contexto** se ejecuta un turno silencioso que guarda lo importante (activado por defecto, solo añade al fichero diario y rechaza duplicados).
- **Recuperación**: herramienta `memory_search` híbrida (vector + palabras clave) si hay proveedor de embeddings, solo palabras clave si no; `memory_get` lee un fichero o rango de líneas. Proveedor de embeddings por defecto: OpenAI; también Gemini, Voyage, Mistral, Bedrock, GGUF local, Ollama, LM Studio o endpoint compatible OpenAI. Con SQLite el artículo académico de la búsqueda habla de FTS + Markdown **[S]**; la página de memoria menciona PostgreSQL con `ts_rank` (no BM25) **[P]**.

### Skills y permisos
- Un skill es una carpeta con `SKILL.md` (frontmatter YAML con `name`, `description`; opcionales `user-invocable`, `disable-model-invocation`, `command-dispatch`...) que enseña al agente cuándo y cómo usar herramientas. Orden de precedencia: espacio de trabajo > proyecto > personales > gestionados > empaquetados > extra. Requisitos declarables (`requires.bins`, variables de entorno, SO). Listas de permitidos por agente. Registro público ClawHub (`openclaw skills install`, `verify`). **[P]** https://docs.openclaw.ai/tools/skills
- La propia documentación: «tratar los skills de terceros como **código no fiable**»; las listas de permitidos del agente **no** son una frontera de autorización de shell; si el agente puede usar `exec` hay que limitarlo aparte (sandbox, listas de exec, credenciales por recurso). **[P]** misma página.

### Proveedores de modelo
- Decenas: Anthropic (API y CLI de Claude), OpenAI (API y Codex), Google, Mistral, xAI, Groq, DeepSeek, OpenRouter, Together, Z.AI...; locales: Ollama, LM Studio, llama.cpp (servidor gestionado o existente), vLLM, SGLang. Selección `provider/modelo`. La página no describe conmutación por error para chat. **[P]** https://docs.openclaw.ai/providers

### Modelo de seguridad
- Una frontera de confianza por Gateway (un operador o un equipo que se fía entre sí); **no** es multiinquilino hostil. Enlaza a loopback por defecto en instalaciones de host (las imágenes de contenedor exponen por defecto y exigen autenticación). Mensajes de desconocidos: emparejamiento por código, lista de permitidos, abierto o desactivado. Perfiles de herramientas (de acceso total sin sandbox a solo lectura), `openclaw security audit` (auditoría de desvíos), `openclaw policy`. Sobre prompt injection solo dice que el contenido no fiable llega al modelo y que se envuelve/acota y se elige el modelo con cuidado. **[P]** https://docs.openclaw.ai/gateway/security

### Incidentes y críticas conocidos (todo **[S]**, cifras dispares: tomarlas como orden de magnitud)
- Auditoría de Koi Security (ene 2026): 341 skills maliciosos de 2.857 en ClawHub (335 de una operación «ClawHavoc», con ladrones de información); otras fuentes hablan de más de 1.000-1.400 más tarde. VirusTotal se integró para escanear skills (feb 2026).
- CVE-2026-25253 (ejecución remota con un enlace WebSocket, CVSS citado como 8,8 o 9,8) y recuentos de CVEs entre 9 y 543 según el blog; entre 42.000 y 135.000 instancias expuestas a Internet según el escáner.
- Fuentes: https://newclawtimes.com/articles/openclaw-security-crisis-nine-cves-135000-exposed-instances-skill-marketplace/ ; https://clawspiral.com/news/2026-05-09-openclaw-security-crisis-135k-instances/ ; https://blog.cyberdesserts.com/openclaw-malicious-skills-security/ ; resumen académico: https://arxiv.org/pdf/2605.25435 (no leído a fondo).

### Qué merece copiarse y qué no transfiere [I]
- Copiable: memoria como ficheros legibles y editables, con memoria curada + notas diarias + pasada de consolidación; volcado de memoria antes de recortar contexto; búsqueda híbrida; planificador persistente con ventanas horarias, «solo si inactivo» y respuesta nula (`NO_REPLY`) para no gastar tokens; disparadores por evento; auditoría de configuración.
- No transfiere: Gateway multicanal (WhatsApp, Slack...), skills de terceros, ejecución de shell, exposición de puertos; el heartbeat periódico (ya retirado por ellos); mucho de su superficie existe porque el agente es un proceso aparte con acceso a todo el equipo, mientras que Quill vive dentro de la app y de una libreta.

---

## 2. «OpenAI dots»

**Identificación: confianza alta (≈90 %).** Existe un producto de OpenAI llamado literalmente «dots» (en minúsculas) y encaja con la descripción «agente 24/7 al que le preguntas lo que sea».

- **dots** [P]: https://openai.com/index/introducing-dots/ (anuncio 2026-09-29; actualización 2026-11-03 añade GPT-6.1 Terra).
  - Agentes siempre activos, cada uno con **su propio ordenador y navegador en la nube**, +4.000 apps mediante plugins, se puede conectar el portátil propio; trabajan en varios proyectos a la vez; avisan por ChatGPT, Slack o Teams; voz.
  - Cuando no trabajas con él hace «investigación proactiva» con acceso **de solo lectura** a las apps conectadas.
  - Memoria: la página no describe una función de memoria aparte; dice que aprende de tus comentarios y que «toma notas para sí mismo» que pueden informar futuras conversaciones según tus ajustes.
  - Permisos: eliges apps; reglas propias (permitir / pedir aprobación / bloquear acciones concretas); sistema de revisión automática de acciones que afecten a cuentas o compartan información; ciertas tareas (cambiar contraseña) siempre son tuyas; vista de actividad para seguir y redirigir; un sistema de monitorización puede pausar el trabajo.
  - Disponibilidad: Pro y Business Premium en mercados elegibles; Enterprise en beta; Plus a nivel mundial según una fuente secundaria. Primer dot sin coste extra. Sin API anunciada. Modelo: GPT-6 Astra (+ GPT-6.1 Terra).
  - Prensa: https://techcrunch.com/2026/09/29/openai-launches-dots-its-bubbly-agentic-avatar/ ; https://www.aljazeera.com/economy/2026/9/30/openai-launches-dots-personal-ai-assistant-built-to-handle-everything **[S]**.
- **ChatGPT Pulse** (2025-09-25, informes matutinos proactivos a partir de memoria, historial y comentarios): la página de ayuda dice que se está **retirando** y que las actualizaciones proactivas pasan a tareas programadas. Candidato descartado como referente actual. **[P/S]** https://help.openai.com/en/articles/12293630-chatgpt-pulse (fecha exacta de retirada no confirmada).
- **Tareas programadas**: aparecen como sustituto de Pulse (ajuste «Permitir actividad proactiva»). No profundicé. **[S]**
- **ChatGPT agent / Operator**: no los investigué a fondo (solo menciones en prensa). **Sin verificar.**
- **Memoria de ChatGPT**: ver sección 3.
- No encontré ningún dispositivo ambiental de OpenAI en esta búsqueda; no lo descarto, no lo comprobé.

---

## 3. Memoria automática en productos y proyectos

| Sistema | Qué extrae / cuándo | Almacenamiento | Contradicciones, olvido | Visible y editable |
|---|---|---|---|---|
| **ChatGPT** [P] help.openai.com/en/articles/11146739 y /8590148 | «Recuerdos guardados» (cuando se lo pides o lo decide él) y «historial de chats» como señal aparte; una versión nueva («improved memory») mantiene un resumen amplio que se actualiza de forma continua, la antigua una lista de elementos | Lista de elementos separada de los chats / resumen | Borrar el recuerdo **y** el chat de origen para eliminarlo del todo; log de borrados hasta 30 días; chats temporales ni usan ni crean memoria | Ajustes > Personalización > Gestionar recuerdos; apagar «saved memories» apaga también el historial |
| **Claude** [S, ayuda oficial vista solo por resumen] support.claude.com/en/articles/11817273 ; TechCrunch 2026-08-25 | Temas individuales guardados a medida que se chatea, no resúmenes tras acabar; también «recuerda esto» | Lista de temas + resumen de memoria; memoria **por proyecto** separada | Se actualiza el resumen chateando con Claude; reset borra todo sin deshacer | Ajustes > Memoria: abrir, editar o borrar cada tema; chat incógnito sin memoria. Por defecto activada en Free/Pro/Max según TechCrunch |
| **Gemini** [P/S] support.google.com/gemini/answer/16598469 | «Información guardada» (explícita), memoria de chats pasados (automática, renombrada «memoria» en marzo 2026 con importación desde otras IA), «Personal Intelligence» (Gmail, Fotos, búsqueda, si das acceso) | No documentado | Se puede preguntar «¿usaste info de chats pasados?»; depende de «Actividad de Gemini» | Editable/borrable en los ajustes; chats temporales no personalizan |
| **Notion AI** [S, ayuda de Notion vista por resumen] notion.com/help/view-your-notion-agent-memories | Crea memorias **mientras chatea contigo**; **no** a partir de otras páginas, comentarios ni apps conectadas | Memorias privadas del usuario, accesibles también vía MCP desde otras herramientas | No documentado | Se ven y se apagan en Ajustes > Notion AI > Memoria (activadas por defecto en el agente personal; apagadas en agentes personalizados); página de instrucciones aparte |
| **OpenClaw** [P] | Ver sección 1: el agente anota mientras trabaja; volcado previo a compactación; barrido «dreaming» | Ficheros Markdown + índice | `USER.md` reemplaza en vez de contradecir; duplicados rechazados al volcar | Ficheros planos editables a mano; `DREAMS.md` para revisión |
| **mem0** [P parcial] docs.mem0.ai/core-concepts/memory-operations/add | Un LLM extrae hechos, decisiones y preferencias de los mensajes nuevos | La página no describe el almacén; modo «solo añadir» (ADD-only): las memorias se acumulan sin sobrescribir ni borrar; `expiration_date` opcional; `infer=False` guarda en bruto | Sin resolución de contradicciones en la versión descrita (diseño anterior con ADD/UPDATE/DELETE: **sin verificar**) | Panel de plataforma o CLI; si se puede editar a mano la página no lo dice |
| **Zep / Graphiti** [P] github.com/getzep/graphiti | Episodios (datos crudos) → entidades y hechos | Grafo de conocimiento temporal con ventanas de validez; Neo4j, FalkorDB, Neptune, o una opción embebida | Un hecho nuevo **invalida** el antiguo y conserva el historial; cada hecho traza a sus episodios (procedencia) | Consulta por API; sin interfaz de usuario final propia. Apache-2.0 |
| **Letta / MemGPT** [P parcial] docs.letta.com ; letta.com/blog/agent-memory | El propio agente edita bloques de memoria «core» (siempre en contexto) y consulta memoria de archivo y de conversación; agentes «sleep-time» consolidan fuera del camino de la respuesta | Bloques de texto en contexto + archivo indexado; MemFS (git, «dreaming») en el SDK nuevo | El agente reescribe sus bloques; consolidación en segundo plano | Bloques editables por API; MemFS permite revisar con git |
| **Obsidian (plugins), Mem, Reflect, Granola** | **No investigados.** Solo encontré que el plugin «Meeting Detector» de Obsidian vigila Zoom/Meet/Teams en segundo plano. | | | |

### Los 2-3 diseños que mejor encajan con «hechos y recuerdos que el usuario ve y edita, alimentados por notas + chats + reuniones» [I]
1. **Lista de hechos atómicos con procedencia (estilo ChatGPT/Claude + procedencia de Graphiti)**. Extracción en segundo plano tras cada chat, reunión o edición de página, cada hecho enlaza a su origen (página, chat, reunión, fecha); el usuario puede editar, borrar o fijar. *Pros*: es lo que el dueño pidió, fácil de mostrar como lista; barato en SQLite. *Contras*: contradicciones y duplicados hay que resolverlos (sustituir vs. conservar histórico); calidad depende del modelo (un modelo local pequeño extrae peor); hechos derivados de contenido no fiable (reunión, web) pueden estar «envenenados».
2. **Ficheros/páginas de memoria tipo OpenClaw (curada + diario + consolidación)**. Memoria como páginas de la propia libreta (p. ej. «Quill: memoria», notas diarias), indexadas como cualquier página y editables con el editor existente; una pasada nocturna o al estar inactivo promueve de diario a curada. *Pros*: la libreta ya es el almacén, la UI de edición ya existe, transparencia total, entra en sincronización/copias. *Contras*: menos estructura para filtrar por origen o caducidad; el tope de inyección obliga a truncar; la memoria queda mezclada con contenido del usuario (hay que decidir si es visible en el árbol).
3. **Grafo temporal de hechos (Graphiti-like)**. Entidades (personas, proyectos) y hechos con ventana de validez y procedencia; ideal para «¿qué se decidió sobre X y cuándo cambió?». *Pros*: manejo correcto de cambios en el tiempo, encaja con reuniones. *Contras*: complejidad alta (extracción de entidades con LLM, resolución de entidades), Graphiti depende de bases de datos externas (existe una opción embebida, no evaluada) y es Python; edición por el usuario más difícil de presentar.
- Combinación realista: 1 como modelo de datos y 2 como mecanismo de consolidación/legibilidad (hecho = fila con procedencia; resumen curado = página). **Esto es observación mía, no recomendación de arquitectura.**

---

## 4. Indexar toda la libreta en local

### Búsqueda híbrida (práctica actual) — **[S]**, sin benchmark de 2026 específico para notas personales
- Patrón común: FTS5 (BM25) + vectores en el mismo fichero SQLite, fusión por **Reciprocal Rank Fusion** (RRF, k=60, sin normalizar puntuaciones). BM25 falla con sinónimos y paráfrasis; los embeddings fallan con identificadores/términos exactos. Reranker cross-encoder (p. ej. bge-reranker-v2-m3) opcional y pesado. Fuentes: https://dev.to/soytuber/building-a-hybrid-rag-in-200-lines-sqlite-fts5-sqlite-vec-rrf-38h1 ; https://builder.aws.com/content/3KJyvPGmUnCxmFR0gG2wGkHoYTR/hybrid-search-and-reranking-what-each-one-actually-buys-you
- Escala 1.000-50.000 páginas: con fragmentos de ~200-500 tokens serían del orden de 10^4 a 10^6 vectores **[I]**; con 1024 f32 son 4 KB por vector (≈4 GB a 10^6; con 768 o 256 dim con Matryoshka o con cuantización int8 baja mucho). La búsqueda exacta de `sqlite-vec` es de fuerza bruta: a 10^5 es cómoda, a 10^6 habrá que medir (**sin medir, inferencia mía**).

### Modelos de embeddings locales
| Modelo | Tamaño | Dim. | Contexto | Licencia | Dato de calidad | Fuente |
|---|---|---|---|---|---|---|
| Qwen3-Embedding-0.6B | 0,6B | hasta 1024 (32-1024) | 32K | Apache-2.0 | MTEB multilingüe 64,33 (media tareas), +100 idiomas | [P] huggingface.co/Qwen/Qwen3-Embedding-0.6B |
| EmbeddingGemma-300M | ≈0,3B | 768 (MRL 512/256/128) | 2K | «gemma» (términos de Google, no OSI; exige aceptar licencia en HF) | MTEB multiling. v2 61,15 (768d), 58,23 (128d); checkpoints QAT Q4/Q8 casi sin pérdida (60,62 / 60,93); no admite float16 en activaciones | [P] huggingface.co/google/embeddinggemma-300m ; developers.googleblog.com/introducing-embeddinggemma |
| BGE-M3 | ≈0,57B | 1024 | 8K | MIT | denso + disperso + multivector | [S] |
| granite-embedding-97m-r2 | 28M activos | — | — | — | muy pequeño, multilingüe (2026) | [S] https://huggingface.co/blog/hotchpotch/bekko-embedding |
- **No pude verificar** velocidad (documentos/s) en CPU ni GPU en Windows, ni tamaños de los ficheros ONNX/GGUF cuantizados, ni calidad en español concretamente. El dueño escribe en español: la comparación multilingüe importa. EmbeddingGemma declara «menos de 200 MB de RAM con cuantización» (blog de Google, **[S/P]**).

### Opciones en Rust
- **fastembed** 7.8.2, Apache-2.0, actualizado 2026-12-09 [P crates.io]. Usa `ort` (ONNX Runtime); característica `directml` para GPU en Windows (en el README); modelos Qwen3 y nomic-v2-moe por candle tras características propias; descarga modelos a una caché (`FASTEMBED_CACHE_DIR`). Sin benchmarks ort-DirectML vs candle. https://docs.rs/crate/fastembed
- **rig-core** trae `InMemoryVectorStore` y crates compañeros para SQLite, LanceDB, Qdrant, etc. (ver sección 5).
- llama.cpp con embeddings (binding o servidor): **no evaluado**. candle solo: **no evaluado**.

### Almacenamiento vectorial junto a SQLite
- **sqlite-vec**: MIT [S de registros]; autor Alex Garcia; pausado y revivido (v0.1.7 2026-03-17, v0.1.8 2026-03-30, **v0.1.9 estable 2026-03-31**); alfas 0.1.10 con ANN (rescore, DiskANN, ivf experimental) hasta 2026-05-18; la rama estable es de fuerza bruta (**[P]** github.com/asg017/sqlite-vec/releases). No confirmé binarios para Windows ni estabilidad tras mayo 2026. Hay un fork mantenido, `@photostructure/sqlite-vec` [S].
- **SQLite `vec1`**: extensión oficial en desarrollo, v0.7 en un post del foro de SQLite de 2026-07-07; sin versión estable que yo haya confirmado. [S]
- **vectorlite** (Rust): aparece en rastreadores; no verificada su licencia ni su estado.
- **sqlite-vector (SQLite.ai)**: licencia Elastic 2.0, **no es código abierto OSI**. [S, vía un issue de Drupal]
- LanceDB/Qdrant: existen como compañeros de rig; no evaluados.

### Libretas cifradas
- No encontré fuente primaria sobre indexar con SQLCipher + extensiones. Opciones lógicas [I]: (a) índice (FTS + vectores) **dentro** de la misma base cifrada, sin filtración pero hay que comprobar que la extensión vectorial es compatible con la variante de SQLite usada para cifrar; (b) índice solo en memoria que se reconstruye al abrir (cuesta tiempo de arranque y energía con 50.000 páginas); (c) fichero de índice aparte cifrado con la misma clave. Los embeddings son una forma de contenido (permiten inversión parcial): conviene tratarlos como datos sensibles. **Sin verificar.**

---

## 5. Abstracción de proveedores con tool calling

### Estado por plataforma (lo que importa)
| | Streaming de tool calls | Llamadas paralelas | Salida estructurada | Contexto | Prompt caching | Fuente |
|---|---|---|---|---|---|---|
| **Ollama** | Sí (el blog 2025 lo anuncia; hay que acumular `thinking`, `content` y `tool_calls` de todos los fragmentos y devolverlos juntos) | Sí (varias en un turno, se devuelven todos los resultados juntos) | Página oficial no encontrada | Depende del modelo/config | No | [P] docs.ollama.com/capabilities/tool-calling ; ollama.com/blog/streaming-tool |
| **LM Studio** | Sí, en fragmentos `delta.tool_calls` que hay que concatenar | Su ejemplo itera varias; el cuerpo no lo explica | No verificado | — | No | [P] lmstudio.ai/docs/developer/openai-compat/tools |
| **llama.cpp server** | La página no lo cubre | Soportado en algunos modelos, **desactivado por defecto** (`parallel_tool_calls: true`) | — | — | — | [P] github.com/ggml-org/llama.cpp/blob/master/docs/function-calling.md |
| **Anthropic** | No verificado en esta sesión | Sí (`disable_parallel_tool_use` lo restringe) | `strict: true` en herramientas garantiza el esquema | No verificado | Sí (mencionado por `genai`) | [P] platform.claude.com/docs/en/agents-and-tools/tool-use/overview |
| **Gemini** | No verificado | Sí; modos `auto/any/none/validated`, `allowed_tools`, «thought signatures» en la serie Gemini 3 | No verificado | — | — | [P parcial] aistudio.google.com/docs/function-calling |
| **OpenAI** | **No investigado** (Responses API existe; async-openai la soporta) | — | — | — | — | — |
- Diferencias que importan [P]: LM Studio tiene modo **nativo** (plantilla con herramientas; modelos con insignia de martillo) y modo **por defecto** (prompt inyectado, calidad variable; si el modelo escribe mal la llamada aparece como texto en `content`); llama-server necesita `--jinja`, cae a un manejador «Generic» más caro en tokens si la plantilla no es reconocida, y la cuantización extrema del KV (`-ctk q4_0`) degrada mucho las llamadas. Anthropic: sobrecarga fija de ~286 tokens de prompt de sistema por usar herramientas (Sonnet 5.5, Opus 5.5).
- Los tamaños de contexto y precios actuales **no se verificaron** para ninguna API.

### Crates Rust (datos de crates.io/docs.rs, 2026-12-10)
| Crate | Versión (fecha) | Licencia | Qué ofrece |
|---|---|---|---|
| `genai` | 0.7.7 (2026-12-03; 0.8.0-alpha.1 también) | MIT o Apache-2.0 | Multi-proveedor: OpenAI, OpenAI Responses, Anthropic, Gemini, Ollama, Groq, xAI, DeepSeek, Mistral, Vertex, Bedrock, OpenRouter, endpoints compatibles; ajustes de `tool_choice` neutros (0.6.4), herramientas integradas tipadas (0.6.3). Su README se presenta como capa ligera. Streaming de tool calls: no confirmado en la página. |
| `rig-core` | 0.47.2 (2026-12-02) | MIT | +20 proveedores, agentes, registro de herramientas, salida estructurada, `conversation` con ramas, almacenes vectoriales (SQLite, LanceDB, Qdrant, etc.). Más framework que cliente. |
| `async-openai` | 0.43.0 (2026-11-01) | MIT | Cliente OpenAI completo (Responses API, SSE); URL base configurable → sirve para LM Studio/llama-server/Ollama compatibles. |
| `ollama-rs` | 0.3.7 (2026-11-28) | «no estándar» en crates.io (**revisar el texto de la licencia**) | Herramientas con `Coordinator` y macro, streaming con herramientas. |
- SDK oficiales de Anthropic para Rust: **no verificado** si existe uno oficial.

### Modelos locales con tool calling en GPU de consumo (finales de 2026) — **todo [S], sin leaderboard BFCL independiente reciente**
- 16 GB: gpt-oss-20b (Apache-2.0, ≈3,6B activos, MXFP4, cabe en ~16 GB) es el más repetido; Apriel-1.6-15B-Thinker (MIT, BFCL v3 autodeclarado 63,5).
- 24 GB: Qwen3.6-35B-A3B, GLM-4.7-Flash (τ²-bench autodeclarado 79,5), Qwen 27B; los blogs no coinciden.
- Pequeños: Qwen3.5-9B BFCL-v4 66,1 y Qwen3.5-4B 50,3 (ficha de Qwen citada por un blog).
- Gemma 4: evidencia contradictoria.
- Fuentes: https://vdf.ai/blog/best-local-llm-for-agents-tool-calling/ ; https://www.promptquorum.com/power-local-llm/best-local-models-tool-calling-2026 ; https://theaibench.ai/use-cases/agents/. **Cualquier decisión debería apoyarse en una prueba propia con las herramientas reales de Quill.**

---

## 6. Detectar una llamada en Windows 11 y mostrar un aviso con botones

### Señales documentadas (sin admin)
1. **Micrófono en uso por una app concreta**:
   - **WASAPI**: enumerar el dispositivo de captura, activar `IAudioSessionManager2`, `GetSessionEnumerator`, comprobar `AudioSessionState` (activa = capturando), ignorar la sesión de sonidos del sistema, identificar la app por `GetSessionInstanceIdentifier`/proceso; para eventos, `RegisterSessionNotification` / `IAudioSessionControl` (cambios de estado). La respuesta aceptada en Microsoft Q&A solo lee una vez, no se suscribe. **[P parcial]** https://learn.microsoft.com/en-us/answers/questions/214055/is-it-possible-to-get-status-or-event-when-device . Observación [I]: las sesiones de captura enumeradas sobre el dispositivo de entrada reflejan apps que **capturan**, no las que solo reproducen.
   - **Registro** `HKCU\...\CapabilityAccessManager\ConsentStore\microphone` (apps empaquetadas) y subclave `NonPackaged` (apps de escritorio): valores `LastUsedTimeStart` y `LastUsedTimeStop`; con `LastUsedTimeStop = 0` la app lo está usando ahora. Solo lo encontré en foros de la comunidad; **no hay fuente oficial de Microsoft sobre la semántica** y una fuente avisa de que Teams aparece directamente bajo `microphone` y no bajo `NonPackaged`. **[S]**; el equivalente es el icono de micrófono de la bandeja de Windows 11.
2. **Proceso/ventana**: Hyprnote describe, como alternativa, detección local de proceso y ventana para Teams (al unirse a una llamada Teams crea una ventana nueva con el título del evento, que se puede cruzar con el calendario). **[S]** https://hyprnote.canny.io/feature-requests/p/auto-start-transcription-for-all-calls
3. **Calendario**: inicio de un evento con enlace de reunión.

### Cómo lo hacen los productos (según su propia documentación)
- Hedy: observa qué app usa el micrófono; tener Zoom abierto no basta; nunca termina la sesión sola. https://hedy.ai/help/automatic-meeting-detection/ **[S]**
- Jamie: exige una app de reunión reconocida con el micrófono; apps no reconocidas (notas de voz, dictado) no disparan; también arranca por calendario si ninguna app usa el micrófono (no arranca si ya graba o si la reunión empezó hace más de 10 min). https://docs.meetjamie.ai/getting-started/auto-start-recording.md **[S]**
- Heizen: micrófono + app/ventana/URL; no graba solo. Wispr Flow: micrófono solo no basta, hace falta llamada detectada en app compatible. **[S]**
- OpenWhispr: micrófono **sostenido** (así cubre Meet en navegador) o calendario; Zoom/Teams/Webex/FaceTime abiertos solo cuentan como contexto; supresión mientras grabas, dictas o en enfriamiento tras acabar; falsos positivos con grabadoras de voz o «pulsar para hablar», se resuelve con «No es una reunión, no preguntar por <app>»; **no se graba nada hasta aceptar**; navegadores y apps de llamadas no se pueden ignorar. https://docs.openwhispr.com/help/meetings/how-meeting-detection-works **[S]**
- Granola: su documentación pública no explica cómo detecta el inicio; captura audio del sistema y del micro localmente sin bot (en Windows los permisos se conceden automáticamente); en macOS el auto-fin necesita admin. **[P/S]** https://www.granola.ai/blog/granola-for-windows-setup-teams-and-zoom-capture-and-what-it-controls
- Otter, Krisp, Fathom, Notion Notetaker: **no encontré** cómo detectan; no afirmar nada de ellos.

### Fiabilidad, falsos positivos y privacidad [I a partir de lo anterior]
- Falsos positivos: dictado, grabadoras, Discord/Slack, apps de música con micro; falsos negativos: llamada con micrófono silenciado en algunas apps (la sesión puede seguir activa o no; **sin verificar**), Meet en navegador con micrófono compartido con otras pestañas.
- Privacidad: leer qué app tiene el micrófono no capta audio; conviene no registrar títulos de ventana más allá de lo necesario y no empezar a capturar hasta que el usuario acepte (patrón común en los productos anteriores).

### Toast con botones desde una app Win32/Rust sin empaquetar
- Documentación de Microsoft [P parcial; la página en inglés devolvió 404 y la consulté a través de resúmenes de buscador y de la guía de Windows App SDK]:
  - Las apps sin empaquetar necesitan un **AppUserModelID (AUMID)** y un **acceso directo en el menú Inicio** con ese AUMID; con identidad de paquete no hace falta.
  - Opción A (completa): **activador COM** (`INotificationActivationCallback`) con un CLSID puesto en el acceso directo (`System.AppUserModel.ToastActivatorCLSID`) y registrado como servidor COM; soporta todas las funciones, incluida la activación con la app cerrada.
  - Opción B (sin COM): se pierden la entrada de texto y la activación en proceso; el CLSID del acceso directo puede ser un GUID cualquiera y no se añade el servidor COM.
  - https://learn.microsoft.com/windows/uwp/design/shell/tiles-and-notifications/toast-desktop-apps (resultado de búsqueda; página en inglés 404 al fetch directo). Windows App SDK ofrece `AppNotificationManager.Register` y manejo de `NotificationInvoked`, y soporta apps sin empaquetar (guía de inicio rápido de septiembre de 2026, en la que aun así se describe un manifiesto de paquete MSIX): https://learn.microsoft.com/en-us/windows/apps/develop/notifications/app-notifications/app-notifications-quickstart **[P]**.
  - **Las notificaciones no funcionan en apps con privilegios elevados** (`Show` falla en silencio) **[P]**; `activationType="background"` se ignora en apps de escritorio, hay que gestionar los argumentos en el código **[P]**.
- Crates Rust **[S, sin leer su código]**: `tauri-winrt-notification` 0.8.1 (2026-07-17) con lista de botones y `on_activated`; `notify-rust` (backend Windows sobre winrt-notification; añade botones con `add_button`; sin AUMID propio usa el de PowerShell); `win32_notif` (apunta a cubrir toda la API de toast); `windows-toast` y `win-toast-notify` (este último avisa de que es inestable). Ninguno consultado documenta claramente la activación COM con la app cerrada. Usar el AUMID de PowerShell o de Edge es un atajo que **no** debería usarse para una app propia.

---

## 7. Seguridad de un asistente que modifica datos y ajustes

- **Marcos de riesgo [S]**: «lethal trifecta» (Simon Willison, jun 2025: datos privados + contenido no fiable + canal de salida) y **«Agents Rule of Two»** de Meta (oct 2025: no dar a la vez más de dos de {procesar entrada no fiable, acceder a datos sensibles, cambiar estado externo/comunicar}; no es sustituto de mínimo privilegio). Fuentes: https://simonwillison.net/2025/Nov/2/new-prompt-injection-papers/ ; https://ai.meta.com/blog/practical-ai-agent-security/ . Patrones de diseño citados: LLM dual y CaMeL (DeepMind); la guía «Designing AI agents to resist prompt injection» de OpenAI (2026) solo la vi como título. El consenso en 2026 es que el prompt injection sigue sin solución general y se reduce el radio de daño (Sophos: https://www.sophos.com/en-us/blog/inside-the-lethal-trifecta-blast-radius-reduction-in-ai-agent-deployments).
- **OpenClaw** [P]: perfiles de herramientas, auditoría, «tratar skills de terceros como código no fiable», listas de permitidos que no son frontera de shell, aislamiento por sandbox; acciones cruzadas entre canales permitidas por defecto salvo configuración.
- **dots** [P]: reglas permitir/pedir aprobación/bloquear, revisor automático de acciones, tareas sensibles siempre del usuario, monitorización que pausa, vista de actividad, contraseñas guardadas sin exponerse al modelo.
- **Claude Code** [P/S]: modos de permiso (el modo «auto» usa un clasificador separado que revisa las acciones; una sonda de inyección revisa los resultados de herramientas); reglas de denegación aplican en todos los modos; el modo manual pregunta ante comandos que no puede analizar. https://code.claude.com/docs/en/permission-modes ; https://www.anthropic.com/research/claude-code-auto-mode ; https://code.claude.com/docs/en/security. Los puntos de control con «rewind» de ediciones los conozco de uso pero **no los verifiqué en esta sesión**.
- **ChatGPT agent / Operator**: **no investigados**.
- **El Quill anterior** (carpeta `docs/referencia/quill-ia.md`) ya tenía: modo Plan con aprobación explícita, confirmación extra para `permanently_delete_page` y `empty_trash`, deshacer por turno («Quill hizo N cambios», solo sesión), servidor MCP con lista de permitidos de lectura por libreta y aprobación por cliente, clave API en texto plano (debilidad conocida).

---

## 8. Ayuda en vivo durante una reunión

- **Productos** [S]: Otter «Live Assist» (agente que se une a la llamada y da consejos «de un vistazo» según la conversación; se le puede hablar con «Hey Otter» en Zoom); Zoom AI Companion (transcripción en vivo en el cliente, sin bot, responde preguntas dentro de la reunión); Microsoft Copilot/Facilitator en Teams (notas coescritas en tiempo real; requiere transcripción; respuestas limitadas en reuniones de más de ~2 h; solo Teams); Fireflies Live Assist. Fuentes: https://www.zoom.com/en/blog/ai-transcription/ ; https://www.techtarget.com/enterprise-software/tip/8-AI-meeting-assistants-to-consider-in-2026 ; https://fireflies.ai/blog/best-ai-meeting-assistant . **No encontré cifras de latencia** de ninguno.
- **Latencia y coste** [I, sin medir]: el trabajo sustancial es recuperar (búsqueda híbrida local sobre ventanas deslizantes de transcripción: milisegundos si el índice está en memoria) y solo ocasionalmente llamar a un LLM; un modelo local de 3-4B activos suele responder en segundos con GPU y bastante más en CPU, a costa de competir con Whisper por la GPU (ya hay transcripción local con Vulkan) – no medido. En la nube el coste crece con el contexto acumulado; el prompt caching de Anthropic y ventanas cortas lo reducen (sin cifras verificadas aquí).
- **UE, breve y factual** [S, sin leer a fondo]:
  - Reglamento de IA, art. 50 (obligaciones de transparencia para sistemas de IA que interactúan con personas, contenido sintético, reconocimiento de emociones/biometría): exigibles desde 2026-08-02; el «Digital Omnibus» retrasó alto riesgo (a 2027-12-02 y 2028-08-02), no el art. 50; para IA generativa ya en el mercado el marcado del art. 50(2) tiene plazo hasta 2026-12-02. Las directrices de la Comisión sobre el art. 50 se habrían publicado el 2026-07-20. https://www.goodwinlaw.com/en/insights/publications/2026/08/alerts-technology-dpc-eu-ai-act-transparency-obligations-now-in-force ; https://www.morganlewis.com/ru/blogs/sourcingatmorganlewis/2026/08/eu-ai-acts-transparency-rules-what-went-into-effect-on-2-august . No pude confirmar si un asistente de reunión cae bajo el deber de interacción del art. 50.
  - RGPD / consentimiento para grabar o transcribir a terceros, base jurídica y derecho español sobre grabación de conversaciones: **no encontré fuentes** (la búsqueda no devolvió guías de la EDPB ni de la AEPD). Los productos citados en la sección 6 optan por pedir confirmación antes de grabar y por notificar; eso es práctica, no una conclusión jurídica.

---

## Decisiones que esto obliga a tomar

1. **Qué significa «24/7» en una app de escritorio local.**
   - A) Solo mientras Folio está abierto (más simple; el aviso de llamada solo funciona con la app abierta).
   - B) Proceso residente en la bandeja o servicio de usuario que sigue vivo con la ventana cerrada (permite detectar llamadas y recordatorios siempre; exige autoarranque, gestión de claves de libretas cifradas y consumo en segundo plano).
   - C) Extra: servicio que despierta por eventos (calendario). Coste: complejidad y permisos. Relacionado con el pendiente «Abrir al inicio».
2. **Modelo de proactividad.** Opciones: planificador persistente con ventanas horarias e «inactivo solo» (OpenClaw), disparadores por evento (llamada detectada, reunión próxima), o ambos. Coste: tokens y batería si hay trabajos periódicos con LLM; decidir si se permite un trabajo periódico «mira si hay algo» (OpenClaw lo retiró como mecanismo por defecto).
3. **Proveedores y claves.** Capa propia fina (`async-openai` + clientes mínimos), `genai` (cubre casi todo) o `rig-core` (más framework). Coste: dependencia de crates muy jóvenes y 0.x, cambios de API, y el caso `ollama-rs` con licencia no estándar. Decidir también si se soporta Quill Cloud (tinta) como proveedor.
4. **Dónde vive la memoria**: hechos con procedencia en tablas, páginas/ficheros de memoria dentro de la libreta, o grafo temporal (sección 3). Coste respectivo: poca estructura vs. mucha complejidad. Decidir además **qué fuentes la alimentan** por defecto (chats, notas, reuniones) y si cada una tiene su interruptor; Notion solo memoriza chats.
5. **Memoria y libretas cifradas / confidencialidad.** ¿Los hechos de una libreta cifrada se guardan dentro de esa libreta (recomendable por coherencia) o en un almacén global? ¿Y los embeddings? Coste: índice por libreta (más espacio, sin búsqueda entre libretas) vs. índice global (fuga potencial).
6. **Índice: dentro de la base cifrada, solo en memoria o aparte cifrado**, y si el motor vectorial es `sqlite-vec` (0.x, MIT, ANN aún en alfa), fuerza bruta propia, o esperar a `vec1`. Coste: riesgo de dependencia vs. código propio.
7. **Modelo de embeddings por defecto**: Qwen3-Embedding-0.6B (Apache-2.0, 1024 dim, más pesado) o EmbeddingGemma (licencia Gemma, 768 dim reducibles, más ligero); ejecutar en CPU o con DirectML; descargar el modelo la primera vez (coherente con la regla de descargas del proyecto). Hace falta medir en el PC del dueño.
8. **Alcance de poder del agente en la app**: solo lectura + propuestas, escritura con aprobación (modo Plan del Quill anterior), o escritura autónoma con deshacer. Decidir qué es «destructivo» (borrar, vaciar papelera, enviar datos fuera, cambiar ajustes de seguridad o claves) y si Quill puede cambiar los ajustes de Quill. Coste: fricción vs. riesgo; con contenido no fiable en contexto (webs, transcripciones) aplicar la Regla de dos.
9. **Contenido no fiable**: qué se hace con texto de reuniones y de la web antes de pasárselo al modelo (marcar como datos, impedir que dispare herramientas con efecto, o aislar en una llamada sin herramientas). Coste: menos capacidad vs. más seguridad.
10. **Ejecución local o nube para cada tarea**: p. ej. extracción de memoria y ayuda en vivo en local (privacidad, latencia variable, compite con Whisper por GPU) y razonamiento pesado con la clave del usuario; y el aviso al usuario de qué sale del equipo. Hace falta política por función, no solo por proveedor.
11. **Detección de llamada**: qué señales usar (micrófono por WASAPI vs. claves del registro, proceso/ventana, calendario) y si la detección está activada por defecto; confirmación siempre antes de grabar; lista de apps ignoradas. Coste: mantenimiento por cambios de Teams/Zoom y falsos positivos.
12. **Aviso nativo de Windows con botones**: acceso directo en Inicio con AUMID y activador COM (funciona con la app cerrada) o solo acceso directo (más simple, pierde activación en proceso). Coste: instalación/desinstalación del acceso directo y manejo de CLSID; interacción con el instalador futuro. Decidir si el aviso puede ser un diálogo propio de Folio como alternativa.
13. **Ayuda en vivo en reunión**: solo recuperación local de notas/hechos relacionados (barata, sin LLM) o además LLM que sugiere preguntas (coste y latencia, más superficie de inyección desde la transcripción). Y cómo se presenta (ventana flotante existente).
14. **Cumplimiento UE**: etiquetado de «Asistente IA» (ya existe), aviso a los participantes de que se transcribe, y qué dice la app al grabar a terceros. Necesita consulta jurídica; esta investigación no la sustituye.
15. **Si hay extensibilidad (skills/MCP)**: ninguna, solo herramientas internas con lista cerrada, o servidor MCP local como el Quill anterior (con lista de permitidos y aprobación por cliente). Coste: superficie de ataque vs. integraciones con Outlook/Jira.

---

## Sin verificar

- Todo lo marcado **[S]** o **[I]** arriba. En concreto:
- Cifras de incidentes de OpenClaw (341/820/1.184/1.400 skills maliciosos; 9/138/543 CVEs; 42.665/135.000 instancias; CVSS 8,8 vs 9,8) y su relación exacta con VirusTotal; estructura de memoria con SQLite en OpenClaw (la página oficial habla de PostgreSQL); gobernanza actual (fundación, donantes, relación con OpenAI); estrellas de GitHub.
- «OpenAI dots»: disponibilidad en Plus a nivel mundial y «gratis hasta el 2027-01-13» (solo fuentes secundarias); ausencia de API; si «dots» corresponde exactamente a lo que el dueño recuerda. No investigué ChatGPT agent/Operator ni tareas programadas en detalle; no busqué dispositivos de OpenAI.
- Memoria: texto exacto de las páginas de ayuda de Claude, Gemini y Notion (vistos por resumen de buscador/fetch); mecánica de resolución ADD/UPDATE/DELETE en mem0 (la página actual describe solo «añadir»); almacén y licencia de mem0; licencia de Letta; Mem, Reflect, Granola (memoria) y plugins de Obsidian: no investigados.
- Embeddings: velocidades en CPU/GPU en Windows, tamaños ONNX/GGUF cuantizados, calidad en español; EmbeddingGemma en ONNX (no se indica en la ficha); compatibilidad de `fastembed` 7.8.2 con DirectML (README visto en versiones 5.x/6.x); rendimiento de `ort` + DirectML vs. candle.
- `sqlite-vec`: binarios para Windows, estado posterior a mayo 2026; `vec1` (si hay versión estable); `vectorlite` (licencia, estado); rendimiento de fuerza bruta a 10^5-10^6 vectores; compatibilidad con SQLCipher.
- Tool calling: streaming de llamadas en llama-server y en la API de Anthropic/Gemini/OpenAI; salida estructurada en Ollama; tamaños de contexto y precios vigentes; prompt caching de OpenAI y Gemini; existencia de un SDK oficial de Anthropic en Rust; licencia exacta de `ollama-rs` (marcada «no estándar»).
- Modelos locales recomendados: todo de blogs y fichas autodeclaradas; no hay BFCL/τ²-bench independiente reciente.
- Windows: semántica de `LastUsedTimeStart/Stop` (solo foros), comportamiento con micrófono silenciado, fiabilidad con Meet en navegador; cómo detectan Otter, Krisp, Fathom, Notion y (el inicio) Granola; detalle de activación COM con la app cerrada para cada crate Rust y licencias de `tauri-winrt-notification`, `notify-rust`, `win32_notif`; la página de Microsoft «Activating toast notifications from desktop apps» devolvió 404 al fetch directo.
- Seguridad: punto de control/«rewind» de Claude Code (conocido de uso, no consultado); ChatGPT agent/Operator; texto de la «Regla de dos» sobre exigir aprobación humana (solo fuentes secundarias).
- UE: RGPD/EDPB/AEPD sobre transcripción y grabación de terceros; derecho español de grabación de conversaciones; si el art. 50 cubre a un asistente de reunión; contenido de las directrices de la Comisión del 2026-07-20 (solo reseñado por despachos).
- Posible desfase: cualquier dato de páginas con fecha anterior a 2026 (Pulse, memoria de ChatGPT, trifecta, Regla de dos) puede estar desactualizado; las páginas de ayuda de memoria de ChatGPT/Claude mezclan versiones.
