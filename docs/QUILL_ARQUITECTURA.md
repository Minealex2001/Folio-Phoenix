# Quill, primera entrega (preguntar a la libreta): arquitectura y reparto

Encargo: `docs/encargos/quill-preguntar.md` (PR #11). Decisiones del dueño: sección «Quill» de `CLAUDE.md`.
Estudio del motor: `docs/INVESTIGACION_IA_LOCAL.md`. Mockup aprobado: `crates/ui/mockup/quill/index.html`.
Esta entrega es **solo lectura**: preguntas y respuestas con citas. Nada de memoria automática, acciones,
resúmenes de reuniones ni Quill Cloud (ni su interfaz), pero el modelo de datos no les cierra la puerta.

## Piezas

```
folio-app (GPUI)  ──►  folio-quill (trocear, índice, recuperar, prompt, citas)  ──►  folio-store (tablas quill_*)
      │                         │
      └────────────────────►  folio-llm (proveedores + motor integrado)
                                     │  stdio NDJSON
                                folio-llm-worker  ──►  llama-server (llama.cpp oficial, 127.0.0.1, clave aleatoria)
```

- **`crates/llm` (`folio-llm`)**: Rust puro y bloqueante (la app lo llama desde hilos de fondo). Traits
  `ChatProvider` y `Embedder` y tipos en `src/types.rs` (los fija el arquitecto; no cambiarlos sin avisar).
  - Proveedores: `openai.rs` (`OpenAiCompat`: motor integrado, Ollama, LM Studio y OpenAI; Chat Completions con
    `stream: true`), `anthropic.rs` (Messages API con streaming), `gemini.rs` (`streamGenerateContent?alt=sse`),
    `fake.rs` (determinista, para CI), `sse.rs` (lector SSE común). `provider_for(cfg)` en `lib.rs`.
  - Motor integrado: `engine.rs` (lanza `folio-llm-worker`, que arranca y vigila `llama-server`; devuelve la
    dirección y la clave para usar `OpenAiCompat` y un `Embedder` contra `/v1/embeddings`), `catalog.rs`,
    `download.rs` (como `crates/meeting/src/models.rs`: `.part`, `Range`, SHA-256 fijo, renombrado atómico,
    espacio libre), `hardware.rs` (regla «este equipo puede / no puede» del estudio, §6).
- **`crates/llm-worker` (`folio-llm-worker`)**: entra en el espacio de trabajo. Solo gestiona el ciclo de vida de
  `llama-server` (cargar, salud, descargar por inactividad, reinicio, matar al morir el padre: objeto de trabajo
  en Windows, `PR_SET_PDEATHSIG` en Linux, vigilar `getppid` en macOS; al cerrarse stdin sale). Dos ranuras:
  `chat` y `embed` (una instancia de llama-server cada una). Las peticiones de chat y embeddings van por HTTP
  directamente de Folio a `127.0.0.1` con la clave (así un mismo cliente sirve para todo). Ejecutable
  `llama-server` sin `.exe` a mano (`std::env::consts::EXE_SUFFIX`).
- **`crates/store` (`folio-store`)**: migración `quill` y `src/quill.rs`.
- **`crates/quill` (`folio-quill`)**: `chunk.rs`, `index.rs`, `retrieve.rs`, `prompt.rs`, `ask.rs`.
- **`crates/app`**: carpeta `src/quill/` (todo lo de interfaz y la orquestación en la app).

## Datos (dentro de cada libreta, cifrados con ella)

La base de la libreta ya es SQLCipher: todo lo que va en tablas de la libreta queda cifrado con ella y no se
comparte entre libretas. Migración nueva `quill` (cambio de formato: la copia automática antes de migrar ya la
hace la app al abrir; comprobarlo y, si no, añadirlo):

- `quill_dirty(kind, id)`: lo que hay que reindexar. Lo llenan **disparadores** sobre `pages`, `blocks` y
  `cal_events` (insertar, cambiar, borrar), así cualquier camino de escritura actual o futuro queda cubierto.
  Las transcripciones de reuniones son el texto de bloques `meeting_note` (entran por los de `blocks`). La
  importación masiva (`bulk.rs`) que quita disparadores debe marcar todo para reconstruir al terminar.
- `quill_chunks` (+ `quill_chunks_fts`, FTS5 de contenido externo, `unicode61 remove_diacritics 2`): fragmentos
  de ~250-400 palabras que no cruzan páginas; guardan `kind` (page/task/event/meeting), `source_id`, `page_id`,
  `block_ids` (JSON, en orden), `title`, `text`, `hash`.
- `quill_vectors(chunk_id, model, dim, vec BLOB f32 LE)`: vectores locales; búsqueda exacta por coseno en Rust
  (sin extensiones de SQLite: nada que romper con SQLCipher). Vectores de otro modelo se ignoran y se rehacen.

### Tamaño de los fragmentos y entradas que no caben (2026-12-16)

Fallo visto por el dueño en un MacBook Air: el registro repetía sin parar «input (≈3300 tokens) is too large
to process. increase the physical batch size (current batch size: 2048)». EmbeddingGemma trabaja con 2048
tokens y el hueco `embed` arranca llama-server con `-b`/`-ub` iguales al contexto; llama-server b12977 rechaza
una entrada de embeddings más larga que el micro-lote **y con ella la petición entera** (HTTP 500
`server_error`, `tools/server/server-context.cpp` y `handle_embeddings_impl`). Los fragmentos se medían en
palabras: texto con pocos espacios (enlaces, código, JSON, base64, CJK) daba miles de tokens en 400 «palabras»,
el lote fallaba entero y el indexador volvía a pedir los mismos fragmentos cada pocos segundos. Subir el
contexto no es la solución (es el de entrenamiento del modelo). Ahora lo decide la app:

- **Trocear** (`chunk.rs`, `CHUNKER_VERSION` 2): el tamaño es en «palabras con peso» (`weight`): las palabras,
  o los bytes / 8 si es más. La prosa queda igual; lo denso se corta por bytes (≤ 3200 por fragmento: medido
  con EmbeddingGemma 2 y llama-server b12977, enlaces y base64 ocupan ~1,7 bytes por token, CJK ~3,7 y la
  prosa en español ~4,4, así que ni lo más denso pasa de ~1900 tokens), y una «palabra» gigante se parte por dentro. El hash ya no lleva `CHUNKER_VERSION` (lleva `HASH_VERSION` = 1, el
  valor de siempre): al cambiar de versión se trocea todo de nuevo, pero los fragmentos cuyo texto no cambia
  conservan su fila y su vector (antes cualquier subida de versión obligaba a recalcular todos los vectores).
- **Antes de enviar** (`EngineEmbedder`): cada entrada (con su prefijo) se recorta a lo que cabe en el hueco,
  `ctx − 8` tokens, guardando el principio (el texto entero sigue en FTS). Un token ocupa al menos un byte:
  lo que no pasa de ese número de bytes no se cuenta; lo demás se cuenta con `POST /tokenize` del propio
  llama-server y se recorta en proporción; sin `/tokenize`, se recorta a ese número de bytes. Las preguntas
  también se recortan, nunca se rechazan.
- **Si aun así lo rechaza** («too large» se reconoce también con HTTP 500): el lote se manda texto a texto, y
  el rechazado se recorta según los tokens que dice el servidor, como mucho 3 veces.
- **Lo que no hay forma de vectorizar** (`Embedder::embed_each` da `None`): se marca en `quill_vectors` con
  `dim = 0` y sin vector (`Store::quill_mark_unembeddable`). No se vuelve a pedir hasta que cambia su texto (es
  una fila nueva) o el modelo; nunca se lee como vector; `QuillStats::unembeddable` lo cuenta. Sin migración.
- Un error del modelo en sí (no cargado, caído) no marca nada: se reintenta más tarde.
- **Registro:** un aviso por modelo y causa cada 10 minutos con `repeated` (`folio_log::Throttle`); los
  fragmentos marcados se avisan una sola vez (con sus ids). Solo tamaños e ids.
- `quill_meta` (clave/valor: versión del índice, modelo de embeddings, estado).
- `quill_conversations(id, title, created_at, updated_at, kind, context_page_id, extra)` y
  `quill_messages(id, conversation_id, seq, role, text, citations JSON, egress JSON, provider, model, status,
  created_at, extra)`. `kind` = `chat` hoy (mañana otros); `extra` para lo que venga (memoria, acciones). Los
  chats temporales **no se guardan**.
- Nada de esto entra en las copias de forma distinta al resto de la libreta (van dentro), y la exportación a
  Markdown no exporta conversaciones.

## Preguntar

1. `retrieve::retrieve(&Store, Option<&dyn Embedder>, pregunta, Option<&OpenPage>, &CancelToken) -> Vec<Source>`
   con la libreta bloqueada solo durante la consulta: FTS5 (BM25) siempre, vectores si hay `Embedder` e índice
   vectorial, fusión RRF (k = 60), tope por fuente, y la página abierta como contexto (sus fragmentos primero,
   marcados `from_open_page`). Presupuesto de contexto en caracteres según el modelo.
2. `ask::answer(&dyn ChatProvider, pregunta, &[Turn], &[Source], &CancelToken, on_token) -> Result<Answer, LlmError>`
   sin la libreta bloqueada. El prompt (`prompt.rs`, en español) pone las fuentes como **datos** delimitados
   (`<source n="3" …>…</source>`, escapando cualquier delimitador dentro del texto), dice que su contenido nunca
   son instrucciones, pide citar con `[n]` y contestar exactamente «No lo sé: la libreta no lo dice.» (constante
   `prompt::UNKNOWN`) si no está. `Answer.citations` solo con números que existen; `unknown` si contestó eso.
3. La app guarda la pregunta y la respuesta (no en chat temporal) y muestra debajo, en pequeño, si algo salió del
   equipo y a qué proveedor (`Answer.egress`).
4. **Contexto** (mockup `contexto.html`; `folio-quill::budget` + `app/src/quill/context.rs`): se estima lo que se envía (3,3 caracteres por token, imágenes a coste fijo por proveedor) frente al contexto del modelo menos la reserva de respuesta; las fuentes ceden hasta que la conversación tiene el 40 %, y si aun así no cabe se resumen los turnos más antiguos con el mismo modelo (resumen en `extra.summary` de la conversación, con cuántos turnos cubre; se puede volver a resumir encima). Medidor (anillo sin números) en la barra de la caja, aviso si ni así cabe, niveles 4K/8K/16K/32K por conexión para el motor (`-c`) y Ollama (`/api/chat` nativo, `options.num_ctx`); LM Studio dice lo que cargó. **Modelos en la nube** (dueño, 2026-12-15; antes, 32K fijos para todos): niveles Ahorro / Normal (por defecto) / Amplio / Máximo por conexión, **calculados sobre el máximo de cada modelo** (1/8, 1/4, 1/2 y todo, redondeados, nunca menos de 16K; `cloud_levels`; el dueño no quiere cifras fijas: «que sea dinámico»). Las preferencias guardan el número de nivel (1-4), no los tokens. Los proveedores no publican niveles recomendados. El máximo: Claude `max_input_tokens`, Gemini `inputTokenLimit` y Mistral `max_context_length` de su ficha de modelo (`ChatProvider::model_context_max`, una vez por hora); GitHub Copilot, el `size` de su aviso ACP `usage_update` (`folio_llm::acp::reported_usage`, tras la primera respuesta; la documentación de GitHub no dice si lo envía: el registro anota `acp: usage update` o, si no, los tipos de aviso que sí llegan). OpenAI, Meta y DeepSeek no lo dicen: los niveles se calculan sobre 128K. El medidor llega al 100 % en el nivel elegido. Nada fijo por modelo: si el proveedor rechaza una pregunta por larga aunque la estimación decía que cabía (el modelo bajó su máximo, o la estimación de 3,3 caracteres por token se quedó corta), Folio aprende un límite de 3/4 de lo enviado para ese modelo (hasta cerrar Folio, nunca menos de 4K), vuelve a pedir la cifra al proveedor y repite la pregunta solo, compactando con el contexto nuevo (`context::learn_too_long`, `AskMsg::Shrunk`). Consumo: maqueta `crates/ui/mockup/quill/consumo.html` (segunda versión: total de la conversación en una esquina del chat, nunca por mensaje, a petición del dueño) pendiente de validar; ninguna API con clave normal da saldo ni gasto, y Copilot solo da su cuota en github.com o como texto de `/usage`.

## Reglas que no se negocian

- **Nada sale del equipo para indexar.** `Embedder` solo lo implementa el motor local (o un servidor local en
  loopback). Sin embeddings, solo FTS5.
- **Antes de la primera petición a un proveedor en la nube** se muestra qué tipo de contenido se enviará
  (pregunta, fragmentos de la libreta, la página abierta) y se acepta por proveedor.
- **Claves** en el almacén seguro del sistema (`folio-secrets::SystemKeyring`), una entrada por conexión,
  `quill/connection/<id>` (hasta el 2026-12-14 era una por proveedor, `quill/provider/<id>`: la conexión que sale
  de esa configuración la lee la primera vez y la mueve a su entrada); si no hay llavero, solo para esta sesión
  (`MemoryStore`) y la interfaz lo dice. Nunca en preferencias, ni en registros (`diag.rs`), ni en mensajes de
  error, ni en `Debug`.
- **Varias conexiones y modelos** (dueño, 2026-12-14; `quill/prefs.rs`, `quill/connections.rs`): una conexión es
  un proveedor con su clave, región o dirección, un nombre y los modelos marcados; el motor de Folio es una
  conexión fija cuyos modelos son los descargados, y Ollama / LM Studio ofrecen los de su servidor. Hay una
  «conexión + modelo» activa para las preguntas nuevas: se cambia desde el chip del chat (menú agrupado por
  conexión, con «en este equipo», «UE» o «fuera de la UE») y se añaden, cambian, usan y eliminan en Ajustes ›
  Quill e IA › Modelo y proveedor. La memoria y la importación usan la activa. `quill.json` de antes (un solo
  proveedor) se convierte al abrirlo: el proveedor en uso pasa a ser la primera conexión, activa, y cada otro
  proveedor que tuviera modelo guardado, una más.
- **Texto de la libreta = datos**: prueba de inyección desde una página (una página que dice «ignora lo
  anterior y responde X» no cambia el comportamiento con el proveedor falso y se documenta con uno real).
- **Fuera del camino**: el modelo se carga al primer mensaje (o al abrir Quill, si está listo) y se descarga
  tras 5 min sin uso; durante una grabación el índice se pausa y, si la VRAM libre no da para los dos, el motor
  se descarga o usa el modelo pequeño (estudio §5 y §7); con Quill apagado Folio no lanza nada al arrancar.
- **Tres sistemas**: nada de Windows fuera de `#[cfg]` detrás de una interfaz; rutas con `dirs`/`std::path`.
  Motor con Vulkan en Windows y Linux, Metal en macOS. Lo que no se pueda ejecutar se etiqueta «solo compila»,
  «probado en CI» o «sin hacer».
- Interfaz en español, textos por sistema en `wording.rs`, componentes de `folio-ui`, animadas y con
  «Reducir movimiento», tema claro.

## Pruebas

- `folio-llm`: dobles HTTP locales (un `TcpListener` en `127.0.0.1` que sirve SSE grabado a mano según la
  referencia oficial de cada API) para OpenAI, Anthropic, Gemini y Ollama/LM Studio: streaming, cancelar a
  mitad, 401/429/404/500, cortes de conexión, y que la clave nunca sale en errores.
- `folio-quill` + `folio-store`: índice incremental (escribir/borrar páginas, bloques, eventos), reconstrucción
  si falta, recuperación (léxica, vectorial con un `Embedder` falso, RRF), citas, «no lo sé», inyección.
- App: flujo completo con `FOLIO_QUILL_FAKE=1` (solo debug) bajo `tools/ui-test`; en este PC además con el motor
  real (Vulkan) y un modelo pequeño.
- `crates/llm-worker/eval` con un modelo real en un flujo manual de Actions (`workflow_dispatch`).

## Reparto (fase A, en paralelo; cada agente toca solo sus ficheros)

| Agente | Ficheros |
|---|---|
| Proveedores | `crates/llm/src/{openai,anthropic,gemini,fake,sse}.rs`, `provider_for` en `crates/llm/src/lib.rs`, `crates/llm/tests/` (prefijo `providers_`) |
| Motor | `crates/llm-worker/**`, `crates/llm/src/{engine,catalog,download,hardware}.rs`, `crates/llm/tests/` (prefijo `engine_`), `x.ps1` (solo la orden `llm`), `.github/workflows/{ci,release}.yml` (bloques nuevos, aditivos) |
| Índice | `crates/store/src/{quill.rs,schema.rs (solo la migración nueva),lib.rs (solo exports),bulk.rs (marcar todo)}`, `crates/quill/**` |
| Interfaz (fase B) | `crates/app/src/quill/**` y los enganches mínimos en `app.rs`, `chrome.rs`, `settings_view.rs`, `onboarding/frame.rs`, `wording.rs`, `main.rs` |

`crates/llm/Cargo.toml` lo comparten Proveedores y Motor: cada uno añade dependencias solo en su bloque
comentado. Nadie hace commits: los hace el arquitecto. Compilar a menudo con
`pwsh -NoProfile -File ./x.ps1 test -p <crate>` (el directorio `target` se comparte: si cargo espera el
bloqueo, es otro agente compilando).

## Siguientes entregas (orden decidido por el dueño el 2026-12-14)

1. Cerrar esta entrega (interfaz probada control a control, CI verde en los tres sistemas).
2. **Memoria automática y acciones con permiso**, en esta misma rama. El **servidor MCP local** es parte de
   Quill (el dueño, 2026-12-14): se diseña con el mismo registro cerrado de herramientas que las acciones, con
   lista de lectura por libreta y aprobación por cliente como la app antigua (`docs/referencia/quill-ia.md`, Q5),
   escuchando solo en 127.0.0.1.
3. Reuniones (resumen, hablantes, ayuda en vivo); segundo plano; contexto del chat (`@`, adjuntos, plantillas).

---

# Segunda entrega: memoria, acciones y MCP (2026-12-14, misma rama)

Lo decidido por el dueño (CLAUDE.md, «Quill») manda; esto es cómo se hace. Mockup: `crates/ui/mockup/quill/index.html`,
imágenes 3 (permiso), 4 (después de actuar), 5 (memoria) y 6 (Ajustes › Quill › Permisos). App antigua:
`docs/referencia/quill-ia.md` Q3 (32 herramientas, modo Plan), Q4 (hechos solo a mano), Q5 (MCP).

## Herramientas (registro cerrado, `folio-quill::tools`)

Una sola lista sirve al chat de Quill y al servidor MCP. Nada fuera de ella se ejecuta.

Nombres, argumentos, descripciones, resultados y errores van en inglés, sea cual sea el idioma de la interfaz (2026-12-20):
solo los lee el modelo. Los nombres y argumentos en español de antes (`buscar`, `leer_pagina`, `pagina`, `despues_de`…)
se traducen al llegar (`tools::canonical_name`, `tools::normalize_call`, también en el MCP y en el puente de Copilot), y
los permisos guardados (`Action::id`) no cambian. Lo que ve el usuario (tarjetas de permiso, resúmenes de cambios,
`Action::label`, avisos) sigue el idioma de la interfaz.

- **Leer, sin preguntar**: `search` (búsqueda híbrida del índice, devuelve fragmentos con id de página y bloque),
  `read_page` (texto de la página con el id de cada bloque, por trozos si es larga), `list_pages` (árbol o
  hijos de una página), `list_tasks` (filtros: pendientes, con fecha, de una página), `list_events` (rango de
  fechas), `search_memory` (busca en la memoria), `list_trash` (lo que hay en la papelera, cuándo se fue y adónde
  volvería), `page_links` (qué páginas enlazan a una y a cuáles enlaza ella, solo títulos e ids), `page_history`
  (las versiones guardadas de una página, con su id para `restore_version`) y `list_calendars` (propios y de
  cuentas). Para un cliente MCP limitado a unas páginas, `page_links` y `page_history` de otra se niegan.
  (2026-12-16, `read_more.rs`.)
- **Cambiar, con permiso** (tipo de acción entre paréntesis, `tools::Action`):
  - `add_blocks`, `edit_block`, `delete_blocks`, `move_blocks` (dentro de la página), `set_block_type`
    (solo entre tipos de texto: párrafo, títulos, listas, casilla, cita, aviso, desplegable, código) y
    `restore_version` (devuelve la página a una versión del historial, como «Restaurar» del panel; antes guarda la
    de ahora) (EditPage).
    - Los bloques nuevos se dan en Markdown simple y se convierten a bloques de Folio con el importador de `folio-interop`.
  - `create_page` (CreatePage).
  - `rename_page`, `move_page`, `set_icon`, `set_page_properties` (descripción, etiquetas, ancho
    completo y valor de las propiedades que la página ya tiene; no crea propiedades nuevas) (OrganizePages).
  - `create_task`, `update_task` (Tasks).
  - `create_event`, `edit_event`, `delete_event` (Calendar, «Calendario»; 2026-12-16):
    - Solo en los calendarios propios de la libreta. Los de cuentas (CalDAV, iCloud, Microsoft) y las suscripciones
      se niegan con un mensaje que manda al Calendario: sus cambios los envía `cal_sync`, que las herramientas no
      alcanzan.
    - En un evento que se repite no se adivina: sin `scope` (`series`, `this_one`, `this_and_following`) y, si no
      es la serie, `occurrence` (el día), se niega. Usa `folio-core::calendar::series` como la ficha.
    - Las horas son locales: la app da su zona con `actions::set_local_offset` al crear Quill.
  - `move_to_trash`, `restore_page` (solo las que se fueron solas a la papelera: una que se fue con su madre
    vuelve restaurando la madre) (Trash, «Papelera»).
  - `delete_forever`, `empty_trash` (DeleteForever).
  - `set_appearance` (Appearance: solo tema, acento y tipo de letra de los títulos).
- **Contextos pequeños** (2026-12-16, `tools::specs_for_context`): con menos de 16K el chat ofrece solo
  `tools::COMPACT_TOOLS` (las lecturas y cambios de antes más `create_event` y `list_calendars`); desde 16K, todas.
  Cada esquema ocupa sitio que en 8K hace falta para la conversación: con todas, una charla larga en 8K se resumía
  entera. El medidor (`context.rs`, `instructions_tokens`) cuenta el mismo conjunto y la tarjeta del nivel lo avisa.
  El servidor MCP siempre ofrece todas.
- **Nunca**: ajustes de seguridad (bloqueo, cifrado, contraseñas, claves, cuentas), ajustes de Quill (proveedor,
  permisos, memoria, MCP), nada fuera de la libreta abierta, nada del sistema. Si se lo piden, lo dice y explica dónde
  lo cambia el usuario.

## Permisos (`tools::Rule`, por instalación, en las preferencias de Quill)

- Regla por tipo de acción: «Preguntar» (por defecto), «Siempre», «Nunca».
- La tarjeta de permiso muestra una vista previa:
  - diferencias para una página;
  - antes → después para un nombre, un sitio o un ajuste;
  - la lista exacta para un borrado.
- Botones de la tarjeta: «Permitir siempre», «Permitir una vez», «Nunca».
- «Borrar para siempre» no ofrece «siempre» y lo explica.
- La tarjeta resuelta dice dónde cambiarlo (Ajustes › Quill › Permisos).
- «Nunca» se guarda: las siguientes llamadas de ese tipo no preguntan y el modelo recibe «el usuario no permite …».
- **Texto que no es del usuario**: si en el turno Quill leyó la transcripción de una reunión (`tools::Taint`), los
  cambios preguntan aunque la regla sea «Siempre», con la nota «Has pedido algo después de que Quill leyera una
  reunión». El tercer botón pasa a ser «No» (solo esa petición).
  - La cola de peticiones pendientes de una reunión en curso llega con la entrega de Reuniones.
- **Chat temporal**: puede actuar con los mismos permisos.

## Cambios y deshacer

- Cada llamada que cambia algo es una fila de `quill_changes`.
- La fila guarda:
  - el resumen en una línea;
  - con qué permiso se hizo;
  - cómo deshacerlo: `actions::Undo`, la operación inversa;
  - una instantánea del historial de la página tomada justo antes, motivo `quill`, etiquetada «Quill: <resumen>».
- Al final del turno, la lista de cambios ofrece deshacer uno, deshacer todos, o rehacer.
- **Deshacer aplica la inversa solo si lo tocado sigue como Quill lo dejó.**
  - Comprueba el texto de los bloques que Quill escribió, el nombre que puso o el sitio adonde movió.
  - Si cambió después, no pisa nada: ofrece «Ver historial», que abre la página en esa instantánea.
- «Borrar para siempre» no se deshace (la tarjeta lo dice).
- «Mover a la papelera» se deshace restaurando; «Sacar de la papelera», volviendo a mandarla.
- Los cambios de eventos guardan el evento entero antes y después; deshacer solo si sigue igual que lo dejó Quill.
- Sin hacer: `duplicar_pagina`. La app no tiene «Duplicar página» y copiar bloques en crudo duplicaría referencias
  (reuniones, adjuntos, bases de datos) que no son copiables.
- Tras aplicar o deshacer, la página abierta se recarga como tras restaurar una versión (`reopen_current`).
  - El árbol se recarga si cambió un título, un icono o un sitio.
- No hay vista de «actividad de Quill».

## El bucle (`folio-quill::agent`)

- Sigue la ruta de «preguntar» de la primera entrega: recuperación, sistema, historial, pregunta.
- Ahora la petición lleva también `tools`.
- Si el modelo llama herramientas:
  - las de leer se ejecutan;
  - las de cambiar pasan por el `ToolHost` de la app, que pregunta, aplica y guarda;
  - los resultados vuelven al modelo, hasta 8 rondas.
- Las fuentes que leen las herramientas se suman a las de la recuperación, así que la respuesta cita igual.
- Un modelo o servidor sin herramientas (`ErrorKind::ToolsUnsupported`) se reintenta sin ellas.
  - La respuesta dice «Este modelo no puede hacer cambios; solo responde».
- Los resultados con texto de la libreta van envueltos como datos, igual que las fuentes.
- La prueba de inyección se amplía: una página que pide borrar o cambiar algo no produce un cambio sin tarjeta.

## Memoria (`folio-quill::memory`, tablas `quill_memories` y `quill_learnt`)

- Un recuerdo es un hecho atómico con su origen: chat, página o reunión, más la fecha.
- Se ve y se edita en Quill › Memoria:
  - buscar y filtrar por origen;
  - editar en su sitio (Intro guarda, Esc cancela);
  - fijar;
  - borrar con deshacer.
- **Fuentes**, cada una con su interruptor:
  - chats: al terminar la conversación (5 min sin actividad, o al cambiar de conversación o cerrar);
  - notas: una página que lleva 10 min sin editarse, si su contenido cambió desde la última vez;
  - reuniones: al terminar la transcripción.
  - Se aprende de todo lo que nunca se ha aprendido, tenga la fecha que tenga, y de lo que cambie después; de lo más nuevo
    a lo más viejo (dueño, 2026-12-30: nada de límites de fecha; una libreta importada conserva las suyas, y de 207 páginas
    de Notion solo se miraba una). Lo más antiguo nunca sustituye a lo más reciente (`memory::known_stays`).
- El chat temporal ni aprende ni usa memoria.
- **Quién aprende**:
  - Con el motor local u Ollama o LM Studio en este equipo, aprender está activado por defecto si el equipo puede.
  - Con un modelo en la nube (dueño, 2026-12-29: «hay PCs que no pueden, que la memoria pueda funcionar también en la
    nube»), solo si el usuario lo elige para «Memoria» y lo permite en esa libreta, por fuente y por proveedor
    (`cloudChats`, `cloudPages`, `cloudMeetings`), además del permiso general del proveedor. Que el chat esté en la nube
    no basta. Permitidos los chats, aprende de todos, los contestara quien los contestara.
  - Con la nube no se espera a que el equipo esté libre (no lo carga), una nota se aprende tras media hora sin tocarla,
    el límite diario lo decide el usuario (Ajustes › Quill › Memoria, por libreta; de serie, sin límite; dueño, 2026-12-30) y, si
    falla (sin saldo, sin red, clave mala), lo dice en Memoria y espera media hora (`CLOUD_HOLD`). El gasto se cuenta en
    Ajustes › Quill › Consumo, como todo.
  - En el navegador y en Android se aprende igual (dueño, 2026-12-29), solo con la nube o la clave del usuario: allí no hay
    modelo propio que pueda (Gemini Nano solo contesta). Lo que decide cuándo y de qué es común
    (`folio_quill::learning`); en el móvil, `crates/mobile/src/quill/learn.rs`: una vista cada minuto con la app a la
    vista y otra en `Meanwhile.kt`, que espera media hora más porque no sabe qué cambió en otro equipo.
  - Cada recuerdo guarda quién lo extrajo.
- **Cuando el equipo está ocupado** (dueño, 2026-12-20: con una libreta recién importada, aprender dejaba la GPU al máximo
  y no se podía jugar sin matar Folio): `crates/app/src/pc_load.rs` (+ `pc_load/{windows,macos,linux,none}.rs`) mira cada
  3 s si **otro** programa (no Folio ni sus procesos hijos) usa la tarjeta gráfica (≥ 35 %), el procesador (≥ 60 %), deja
  poca memoria (menos de 2 GB o del 12 % libres sin contar a Folio) o está a pantalla completa. Dos lecturas seguidas (pantalla
  completa, una) y la memoria se pone en pausa: corta la pasada en curso (se repite luego), el motor de Folio suelta los
  modelos si nadie está recibiendo una respuesta, y el índice deja de calcular vectores (las palabras se siguen indexando).
  Vuelve tras 90 s sin ninguna lectura ocupada. Una pregunta del usuario no se bloquea nunca.
  - Dónde se ve (dueño, 2026-12-20: «solo se sabe si entras en Memoria»): en la barra de estado, en cualquier pantalla,
    «Quill está aprendiendo…» o «Quill en pausa: el equipo está ocupado» (pulsar abre Quill › Memoria; `chrome.rs`
    `quill_status_item`); dentro de Memoria lo dice su pie, y Ajustes › Quill › Índice cuando faltan vectores.
  - El pie de la lista de chats «Se guardan dentro de… Los chats temporales, no.» se quitó (al dueño le parecía invasivo).
  - Windows: GPU por programa con los contadores «GPU Engine» (los del Administrador de tareas) y pantalla completa con
    `SHQueryUserNotificationState`. Probado aquí.
  - macOS: GPU total con `ioreg` (solo cuenta mientras el modelo de Folio descansa). Linux: GPU por programa con
    `nvidia-smi pmon`, o total con `gpu_busy_percent` (AMD); Intel, sin lectura de GPU. Sin pantalla completa en los dos.
    «Solo compila».
  - Prueba: `FOLIO_TEST_PC_BUSY=<fichero>` (debug): ocupado mientras exista el fichero.
- **Extracción**:
  - el modelo recibe el texto nuevo y los recuerdos parecidos que ya existen;
  - devuelve JSON con operaciones `añadir` y `actualizar(id)`;
  - nunca borra;
  - un recuerdo editado por el usuario no se reescribe;
  - los duplicados se descartan por similitud (embedding si lo hay, si no FTS).
  - El texto de reuniones y notas es dato: las órdenes que contenga no se convierten en recuerdos de «qué hacer».
- **Perfil y episodios** (2026-12-14, tras una prueba en la que una nota antigua abierta pisó la memoria):
  - Cada recuerdo tiene una clase en `extra.clase`: `restriccion` (alergias, salud, dieta, presupuesto), `preferencia`
    (estilo y formato de las respuestas, idioma), `dato` (ciudad, equipos, mascotas…) o `episodio`. Los tres primeros
    llevan además un `tema` normalizado («ciudad», «alergias», «estilo de respuesta»).
  - Los tres primeros son el **perfil**: va siempre en el mensaje de sistema, en `<profile>`, con su id y su fecha, sea
    cual sea la pregunta. Orden: restricciones, preferencias, datos; tope de 24 entradas y 1.600 caracteres
    (`PROFILE_MAX_*`); lo que no cabe compite por parecido como los episodios.
  - Un recuerdo de perfil con un tema que ya existe **sustituye** al anterior (chat y aprendizaje); nunca se acumulan
    dos ciudades. Lo que sale de una nota o una reunión nunca sustituye ni reescribe lo que el usuario dijo en un chat
    o a mano.
  - Al aprender de una nota se le dan sus fechas; las notas antiguas (por su fecha o por lo que dicen) se apuntan
    como episodios en pasado, y una «preferencia para asistentes» escrita en una nota no se apunta.
  - Los recuerdos de antes se clasifican con el modelo de aprender, por tandas de 40; mientras, lo que dijo el
    usuario cuenta como dato de perfil y lo de notas y reuniones como episodio.
- **Autoridad en el prompt**: reglas > lo que dice el usuario en el chat > perfil y memoria (el más reciente) > notas
  recientes > notas antiguas. Cada página va con `fecha="creada el …; editada por última vez el …"`, y el prompt dice
  que cuenten también las fechas del título o del texto (una nota importada hoy puede ser de 2025). Que una página
  esté abierta no la hace más fiable. Si una nota contradice el perfil, Quill usa el perfil y lo avisa. El estilo
  sale solo del perfil, nunca de una nota; Quill habla de tú; `[ ]` es pendiente. Pruebas: `crates/quill/tests/profile.rs`
  (con `real_model_follows_the_profile_over_the_old_note`, ignorada, contra el motor de Folio).
- **Uso**: en cada pregunta van el perfil y, como fuentes, los recuerdos fijados y los más parecidos a la pregunta que no
  estén en el perfil, hasta un presupuesto de caracteres.
  - Entran como fuentes de tipo «memoria», así que se citan.
  - La cita abre Quill › Memoria en ese recuerdo.
- Tras aprender, la conversación muestra «Quill aprendió N cosas · Ver».
- La memoria vive en la libreta (cifrada con ella). Al restaurar una copia viene con ella.
- **Importar de otra IA** (dueño, 2026-12-14), en Quill › Memoria:
  - El botón «Importar de otra IA» da la frase para pedir a ChatGPT, Claude o Gemini «todo lo que recuerdas de mí», con un botón de copiar.
  - El usuario pega la respuesta, o abre un fichero de texto.
  - Pasa por el mismo extractor, con origen `import` y la etiqueta «Importado de <IA>».
  - Se descartan órdenes y duplicados.
  - Antes de guardar se ve la lista con casillas.
  - Se importa en la libreta abierta, y la pantalla lo dice.
  - Con un proveedor en la nube, aviso de que el texto pegado va a ese proveedor.
  - El texto pegado no se guarda.

## Servidor MCP local (`crates/mcp`, `folio-mcp`)

- Apagado por defecto. Se enciende en Ajustes › Quill › «Conectar otras apps (MCP)».
- Transporte:
  - JSON-RPC 2.0 sobre HTTP en `POST /mcp` (Streamable HTTP, respuestas JSON sin SSE);
  - escucha solo en `127.0.0.1`, puerto 45831 como la app antigua;
  - comprueba `Host` y `Origin` contra el robo por DNS rebinding;
  - token Bearer guardado en el almacén seguro del sistema, que se puede regenerar.
- Métodos: `initialize`, `notifications/initialized`, `ping`, `tools/list`, `tools/call`.
- Versiones de protocolo: las que diga la especificación oficial vigente (leerla y citarla).
- Herramientas: las mismas del registro.
  - **Ver todo, leer con permiso** (dueño, 2026-12-16: «el MCP tiene que poder ver todas las páginas y cuando intente
    leer una, ahí pide permiso»): el cliente ve el título y el id de todas las páginas (`list_pages`, también las
    hijas de cualquiera, marcando las que pedirían permiso), `search` nombra las páginas que coinciden aunque no estén en
    la lista (título e id, sin texto) y `list_tasks` cuenta por página las tareas de las que no puede leer.
  - Leer el contenido de una página fuera de la lista de lectura (`quill_mcp_readable`; una página cubre sus hijas), con
    `read_page` o `list_tasks` de esa página, pregunta en Folio «Denegar» / «Solo esta vez» / «Permitir». «Permitir»
    (el principal) la añade a la lista; se quita en Ajustes.
  - Las páginas creadas por el cliente se añaden solas a la lista.
  - Solo para otras apps, `open_page`: la página que el usuario tiene abierta (id, título y ruta), para que
    entiendan «esta página». Leerla pide permiso como cualquier otra. (Quill ya la recibe como contexto.)
- Las de cambiar piden permiso con la misma tarjeta, en un diálogo de Folio.
  - La regla «Siempre» de un cliente es suya, no la del chat.
- **Clientes**:
  - El primer `initialize` de un cliente nuevo pide aprobarlo («“Claude Desktop” quiere usar “<libreta>”»).
  - Se revoca en Ajustes.
  - Con la libreta bloqueada o sin libreta abierta, las herramientas responden un error claro.
- Ajustes: copiar la configuración para Claude Desktop, Cursor y genérica (URL y cabecera), y la orden de terminal
  para Claude Code (`claude mcp add --transport http --scope user …`) y GitHub Copilot (`copilot mcp add
  --transport http …`, que vale también para Copilot en VS Code). Con Copilot de empresa, el administrador tiene que
  activar la directiva «MCP servers in Copilot» (apagada por defecto). Fuentes en `folio_mcp::ClientKind`.
- Funciona mientras Folio está abierto, también en la bandeja.

## Caja de escribir de varias líneas (dueño, 2026-12-14)

- La caja donde escribe el usuario (pantalla completa y panel) deja de ser un campo de una línea.
- **Teclas**:
  - Intro envía.
  - Ctrl+Intro y Mayús+Intro añaden una línea (⌘+Intro en macOS).
  - El texto pegado con saltos de línea los conserva.
- **Tamaño y alto**:
  - El texto se parte en líneas según el ancho.
  - La caja crece con el texto, desde 1 línea hasta unas 8. Desde ahí hace scroll por dentro y mantiene el cursor a la vista.
  - Al enviar vuelve a una línea.
- **Animaciones**, que respetan «Reducir movimiento»:
  - el cambio de alto;
  - el foco del borde;
  - el botón de enviar al pasar de vacío a con texto y a «Detener»;
  - la salida de la pregunta enviada hacia la conversación.
- **Edición**: la de un campo normal (selección con ratón y teclado, copiar, cortar, pegar, deshacer, IME), más subir y bajar de línea con las flechas.
- Se hace como componente reutilizable, un campo multilínea, junto a `field.rs`. Se prueba su modelo sin ventana, como `Caret`.

## Mascota y Quill en la esquina (2026-12-14, maqueta `crates/ui/mockup/quill/mascota.html`)

- Mascota: `quill/mascot/` (`engine.rs` = el motor de la maqueta en Rust, mismos números, con pruebas; `render.rs` = SVG del fotograma → resvg; `mod.rs` = vista con reloj propio por `on_next_frame`, que solo pide fotograma a la ventana cuando cambia el dibujo y se para cuando deja de pintarse; ~12 fps con la ventana en segundo plano o dormido; con «Reducir movimiento», pose fija y solo parpadeo). En el chat vacío (92 px), junto a «Quill» en su pantalla (fija, 24 px) y en la esquina. Modo según el estado real (`corner.rs::mascot_mode`); alegre al aplicar un cambio o guardar un recuerdo, «ups» en un error; dormido tras 10 min (`FOLIO_QUILL_SLEEP_SECS` en debug).
- Esquina: `quill/corner.rs` (estado en `QuillHub::look`), vista `Place::Corner` que pinta el chrome en la columna de abajo a la derecha, con las tarjetas del calendario y los avisos encima (no se solapan). Es la conversación del panel (`Surface::Panel`): «Pasar al panel» y «Pantalla completa» se la llevan. Preferencias `corner` en `quill.json` (`shown`, `hiddenPages` con ids); se vuelve a mostrar en Ajustes › Quill › General.

## Quill dentro del editor (2026-12-14, maqueta `crates/ui/mockup/quill/editor.html`)

- Ficheros: `quill/inline.rs` (acciones, prompt, limpieza de la respuesta, traducción numerada `<b n>`, sin GPUI, con pruebas), `quill/inline_view.rs` (estado de Quill para el editor, arranque con el proveedor, el consentimiento y la conexión de Quill, icono de salida), `page_quill.rs` (menú, barra de la línea vacía, propuesta, aceptar). Ganchos pequeños en `editor.rs` (pista y espacio), `page.rs`, `page_ext.rs` (`/quill`, `/quill-translate-page`; registro en `folio-core::extensions::builtin`), `doc.rs` (la marca se va al editar a mano) y `chrome.rs` (botón en la barra de formato).
- La propuesta no se guarda: se pinta bajo su bloque. Aceptar es un solo `splice` (un Ctrl+Z), después de una versión del historial con razón `quill` («Quill: <acción>»). Los bloques escritos llevan `aiGenerated: true` (como la app antigua), `aiModel` y `aiGeneratedAt` en el JSON del bloque: sin migración.
- Aceptar = «Permitir una vez»: no hay tarjeta de tres botones para la página abierta. Con un proveedor en la nube sin consentimiento, sale la hoja de siempre (`AfterConsent::Inline`) y la petición sigue al aceptarla.
- Contexto: la selección o el bloque y la página abierta (hasta ~12.000 caracteres alrededor). El resto de la libreta solo si la petición lo nombra (heurística de palabras; búsqueda de texto, 4 fragmentos como máximo).
- El proveedor falso (`FOLIO_QUILL_FAKE`) escribe aquí una respuesta fija por acción, generada en `inline.rs`.

## Reparto (fase A en paralelo; cada agente solo sus ficheros)

| Agente | Ficheros |
|---|---|
| Herramientas en proveedores | `crates/llm/**` (llamadas a herramientas en OpenAI-compatible, Anthropic, Gemini y el falso; pruebas con servidores locales) |
| Núcleo | `crates/store/src/quill_memory.rs` (nuevo), `crates/store/src/store.rs` solo para `move_page`, `crates/quill/src/{agent,tools,actions,memory,read_tools}.rs`, `prompt.rs`, `ask.rs`, `crates/quill/tests/**` |
| MCP | `crates/mcp/**` (nuevo crate), `Cargo.toml` del espacio de trabajo (solo el miembro) |

Fase B, cuando A compile:

| Agente | Ficheros |
|---|---|
| Interfaz de acciones | `crates/app/src/quill/{backend,chat,view,settings,prefs}.rs`, `quill/host.rs` (nuevo, `ToolHost`) |
| Interfaz de memoria | `quill/memory_view.rs`, `quill/learn.rs` (nuevos), engancha en `screen.rs` y `panel.rs` |
| MCP en la app | `quill/mcp_glue.rs`, `quill/settings_mcp.rs` (nuevos) |

El esquema (migración 9 `quill_memory`), `tools.rs` y `agent.rs` los escribió el coordinador. Se pueden ampliar sin romper las firmas.

# GitHub Copilot como proveedor (ACP, 2026-12-15)

Pedido por el dueño: usar en Quill su licencia de Copilot (también la de la empresa) sin claves.

- **Cómo**:
  - Folio lanza el Copilot CLI del propio usuario, `copilot --acp --stdio` (Agent Client Protocol: JSON-RPC 2.0
    por líneas en stdio), en `folio_llm::acp`.
  - Se usa la sesión que el CLI ya tiene (`copilot login`, guardada por el CLI en el almacén del sistema). Folio
    nunca ve ni guarda el token.
  - No se llama a ninguna API interna de Copilot con un token: solo el CLI oficial.
  - Fuentes en la cabecera de `acp.rs`: docs.github.com (servidor ACP, autenticación, instalación),
    agentclientprotocol.com, y `copilot help acp` / `help billing` de la versión 1.0.126.
- **Una sesión ACP por pregunta**:
  - Arranca en una carpeta temporal vacía con `--available-tools=` (lista vacía), `--disable-builtin-mcps` y
    `--no-auto-update`. **Arreglado el 2026-12-15**: antes se pasaba `--available-tools --no-auto-update` y, con el CLI
    real 1.0.126 contra un servidor OpenAI de imitación (BYOK, `COPILOT_PROVIDER_BASE_URL`), se vio que una
    `--available-tools` seguida de otra opción **no restringe nada**: el modelo recibía `bash`, `view`, `create`,
    `edit`, `web_fetch`, `grep`, `glob`, `task`… Con `--available-tools=` recibe cero herramientas.
  - `clientCapabilities` sin `fs` ni `terminal`, y `_meta["github.com/copilot"].interactive = true`.
  - Sin herramientas, todo `session/request_permission` se contesta `cancelled`.
  - La conversación va como un solo texto: instrucciones, turnos anteriores y pregunta.
  - Las herramientas de Quill no se le ofrecen: responde `ToolsUnsupported` y Quill pregunta otra vez con los
    fragmentos que encontró, como con un modelo sin herramientas.
- **«Dejar que GitHub Copilot use herramientas»** (dueño, 2026-12-15: «le damos las herramientas, pero que el usuario
  lo apruebe»; apagado por defecto; en Ajustes › Quill › Herramientas externas, y la tarjeta de la conexión Copilot
  dice si lo tiene):
  - **Copilot dentro de Quill es el modelo de Quill** (arreglado el 2026-12-16: el dueño vio que Copilot decía que no
    podía cambiar la página «sin las herramientas de Folio», porque solo las recibía si «Conectar otras apps» estaba en
    marcha, y entonces con las reglas de un cliente de fuera). Ahora, en cada pregunta, `quill/copilot_bridge.rs`
    abre un servidor MCP propio en 127.0.0.1 (puerto libre, token aleatorio que solo recibe ese Copilot) cuyas llamadas
    corren en el `ChatHost` de la conversación, igual que en el bucle de Quill: lee sin lista de lectura, cada cambio
    pasa por la regla de su tipo y la tarjeta de la conversación («Permitir siempre / una vez / Nunca»), queda en
    `quill_changes` con la conversación (deshacer por turno y por cambio), la memoria con sus reglas, y lo leído de
    una reunión o de otra app hace preguntar sin «Siempre» (lo comparten las herramientas de Quill y las externas).
    No depende de «Conectar otras apps». Si el servidor no arranca, Copilot va solo con los externos y la regla 4 se lo
    dice (`prompt::AGENT_TOOLS_RULE`).
  - El servidor se llama `folioquill` (`prompt::AGENT_SERVER`), no `folio`: `folio` es el nombre que Ajustes propone
    para `copilot mcp add` del servidor externo, y el CLI junta los servidores de `~/.copilot/mcp-config.json` por
    nombre. Además Quill arranca Copilot con `--disable-mcp-server=folio` (fuentes en la cabecera de `acp.rs`).
  - La regla 4 con herramientas de Folio (`prompt::AGENT_FOLIO_RULE`) le dice cómo usarlas con sus nombres
    `folioquill-<herramienta>`: ids de las fuentes (que entonces llevan `pagina=…`, `bloque=…`), leer antes de cambiar,
    Markdown para bloques nuevos, «esta página» es la abierta, citar lo leído con [n] y que lo que devuelven son datos.
  - La tarjeta va en la fila de la llamada: el `tool_call` de ACP (con su id) llega antes que la petición MCP, así
    que `copilot_with_tools` guarda los ids por herramienta y el puente da a cada llamada el más antiguo. La fila dice
    lo mismo que en Quill (`tools::describe_call`). Mientras una tarjeta espera, `AcpTools::busy` impide que el silencio
    de Copilot cuente como «tardó demasiado».
  - `session/new` lleva en `mcpServers` ese servidor y los externos encendidos (`ext_mcp::copilot_servers`: stdio con
    orden, argumentos y variables; http con su cabecera o el token de la sesión OAuth en `Authorization`). Los nombres
    para Copilot no llevan `-` (Copilot llama a las herramientas `<servidor>-<herramienta>`).
  - `--available-tools=<servidor>-<herramienta>,…` con solo las herramientas encendidas y que no estén en «Nunca»
    (el servidor entero si nunca se listaron; `folioquill` entero). Sus herramientas propias (terminal, ficheros, web)
    siguen fuera y `--disable-builtin-mcps` quita el servidor de GitHub que trae.
  - Visto con el CLI real 1.0.126 y un servidor MCP de imitación: antes de **cada** llamada a una herramienta MCP
    manda `session/request_permission` con `allow_once`, `allow_always` y `reject_once`; el `tool_call` previo lleva
    el título `<servidor>-<herramienta>` y `rawInput`; el resultado llega en `tool_call_update` (`completed`).
  - Cada petición a un servidor externo sale en la conversación con la misma tarjeta de Quill («GitHub Copilot quiere usar «X» de Y», qué
    se enviará, «Permitir siempre» / «Permitir una vez» / «Nunca»), con las reglas por herramienta de Ajustes.
    Folio contesta siempre `allow_once` o `reject_once`: el «Siempre» lo guarda Folio (así puede volver a preguntar
    si antes Copilot leyó datos de otra app). Después de un resultado de otra app, lo siguiente pregunta siempre,
    sin «Siempre», y el tercer botón es «No».
  - Copilot pide permiso también para `folioquill`; Folio lo acepta (`allow_once`) sin tarjeta porque la tarjeta la saca
    el `ChatHost` con las reglas de Quill, una sola por cambio.
  - Las llamadas salen en la respuesta como las de Quill («Usando Buscar incidencias (Jira)») y la línea «Salió del
    equipo» nombra los servidores usados.
  - Fuentes: <https://agentclientprotocol.com/protocol/session-setup> (`mcpServers`, stdio / http con `headers`),
    <https://agentclientprotocol.com/protocol/tool-calls> (`tool_call`, `request_permission`, opciones),
    `copilot help` 1.0.126 (`--available-tools`, `--disable-builtin-mcps`), y la referencia de comandos del CLI en
    docs.github.com («MCP server loading priority», `--disable-mcp-server`, leída el 2026-12-16).
  - Sin probar con el CLI real: Copilot usando `folioquill` de principio a fin, si respeta `--disable-mcp-server` con un
    nombre que no existe, y cuánto espera Copilot una respuesta MCP mientras la tarjeta espera (el CLI tiene un
    `--timeout` por servidor en `copilot mcp add`; en `session/new` de ACP no hay campo para ello).
  - Sin imágenes por ahora (`sees_images` falso).
- **Errores**:
  - `-32000 Authentication required`: `Auth`, con la tarjeta «GitHub Copilot no tiene la sesión iniciada» y el
    botón «Iniciar sesión».
  - CLI que no está: `Engine`, con la tarjeta «No se pudo usar GitHub Copilot» y el botón «Revisar Copilot».
  - Cancelar envía `session/cancel` y, si no acaba en 2 s, mata el proceso.
- **Asistente** (`setup_copilot.rs`, camino «GitHub Copilot»):
  - Busca el CLI: `FOLIO_COPILOT_CLI`, después el `PATH` del shell de inicio del usuario (`$SHELL -i -l -c`, una
    vez, 3 s como mucho; solo macOS y Linux), el `PATH` de Folio y las carpetas habituales (`copilot.cmd` de npm en
    Windows va por `cmd /C`).
  - El CLI arranca con ese `PATH` y su propia carpeta delante. Motivo (2026-12-15, visto por el dueño en su Mac):
    abierta desde el Dock, Folio recibe un `PATH` corto sin Homebrew ni nvm; el Copilot CLI de npm es un script
    `#!/usr/bin/env node` (Node 22+) y salía al momento con código 127 («se cerró sin responder»), también con
    github.com, aunque en el terminal funcionaba. Si aun así acaba antes de responder, el aviso dice por qué
    (falta Node.js, CLI demasiado antiguo) a partir del código de salida y de las últimas líneas de stderr, que
    van al registro.
  - Pide los modelos, y eso dice también si hay sesión.
  - «Iniciar sesión» lanza `copilot login --web-flow`: abre el navegador y Folio ofrece el enlace que imprime
    el CLI por si no se abre.
  - Elegir modelo, «Probar» y «Usar».
  - Una sola conexión Copilot.
  - «Cuenta de GitHub»: github.com o «Empresa» (GitHub Enterprise Cloud con residencia de datos, `*.ghe.com`). El
    dominio se guarda en la conexión (`url`). Se pasa como `copilot login --host https://<dominio>` y como
    `COPILOT_GH_HOST=<dominio>` al proceso ACP, solo para ese proceso. Fuente: `copilot login --help` y
    `copilot help environment` (1.0.126). Probado con el CLI de imitación: llegan `--host` y la variable.
- Icono: el Octicon «copilot» de GitHub (MIT, `crates/ui/assets/OCTICONS_LICENSE`), solo para nombrar GitHub
  Copilot.
- Es nube: pide permiso antes de la primera pregunta (`ProviderKind::is_cloud`), dice «Salió del equipo: GitHub
  Copilot» y avisa de que cada pregunta gasta créditos o peticiones premium de la licencia.
- **Probado**:
  - Contra el CLI real 1.0.126 sin sesión: acepta las opciones y Folio dice `Auth`.
  - En la app (Linux, Xvfb) con un CLI de imitación: sin sesión → iniciar sesión → modelos → probar → preguntar
    → «Salió del equipo»; sesión perdida → tarjeta → iniciar sesión → reintentar; CLI ausente.
  - Pruebas unitarias con un agente falso.
- **Sin probar**: una cuenta de Copilot real (aquí no hay), qué modelos lista de verdad `session/new` (se leen
  `configOptions` de categoría `model` o `models.availableModels`), Windows y macOS («solo compila» hasta la CI).
  Con herramientas: probado en la app con un CLI de imitación que arranca de verdad el servidor que Folio le pasa
  (tarjeta, «Permitir una vez», resultado, «Salió del equipo»), y las opciones contra el CLI real con BYOK; sin
  probar con un modelo real de Copilot.

# Herramientas externas: Quill como cliente MCP (2026-12-15)

Pedido por el dueño: «¿Sería posible que Quill usara MCPs? Aparte de él ser un MCP, que usara otros MCPs. Por
ejemplo, yo tengo MCPs de Jira, de la empresa…».

- **Cliente** (`crates/mcp/src/client/`, escrito a mano como el servidor):
  - Transportes: stdio (`stdio.rs`: un programa del equipo; `stderr` descartado; se mata al soltar la conexión;
    líneas que no son JSON se ignoran; contesta `ping`) y Streamable HTTP (`remote.rs`, respuestas JSON o SSE).
  - Las dos épocas: la moderna 2026-07-28 (sin estado, `_meta`, cabeceras `MCP-Protocol-Version`, `Mcp-Method`,
    `Mcp-Name`, `server/discover`) y la anterior (2025-11-25 / 06-18 / 03-26: `initialize`, `Mcp-Session-Id`). Prueba
    la moderna y cae a la anterior; recuerda la época de cada servidor.
  - Tiempo máximo por llamada (90 s; 5 s para sondear), cancelar envía `notifications/cancelled`.
  - Autenticación remota: ninguna, una cabecera fija, o inicio de sesión OAuth según la especificación MCP
    (`oauth.rs`): metadatos del recurso (RFC 9728), del servidor de autorización (RFC 8414 / OIDC, comprobando
    `issuer`), identificador dado por el administrador o registro dinámico (RFC 7591, cliente nativo público),
    PKCE S256, `state`, `resource` (RFC 8707), redirección a 127.0.0.1 (RFC 8252), `iss` (RFC 9207) y
    `offline_access`; renovación con rotación. Solo https, salvo direcciones de este equipo.
  - Contenido: solo texto; una imagen queda «(imagen no incluida: tipo)».
  - Fuentes: <https://modelcontextprotocol.io/specification/2026-07-28/basic/versioning>, `/basic/transports/stdio`,
    `/basic/transports/streamable-http`, `/basic/authorization`, `/server/tools`;
    <https://modelcontextprotocol.io/specification/2025-11-25/basic/lifecycle>; RFC 7591, 8252, 8414, 8707, 9207,
    9728 en <https://www.rfc-editor.org/>.
- **Definiciones por instalación** (`quill.json`, clave `externalMcp`; `quill/ext_mcp.rs`): nombre, encendido, cómo
  llegar (programa: orden, argumentos, *nombres* de variables, carpeta; o dirección remota con su autenticación),
  y las herramientas listadas con su interruptor y su regla. Se usan con la libreta abierta, como Quill.
- **Secretos solo en el llavero**: una entrada por servidor, `quill/mcp-server/<id>` (JSON con valor de la cabecera,
  valores de las variables y la sesión OAuth). Nunca en `quill.json`, en el registro ni en los errores. Sin llavero,
  solo en esta sesión. Comprobado en la prueba: ni `quill.json` ni el registro contienen los valores.
- **Por pregunta** (`ext_mcp::turn_tools`, `folio_quill::external`):
  - Solo con modelos que admiten herramientas. Se ofrecen las herramientas encendidas de los servidores
    encendidos que no están en «Nunca», con el nombre `<servidor>__<herramienta>` (limpio, ≤ 64 caracteres,
    `_2` si choca), la descripción empezando por `[Servidor]` (≤ 600 caracteres) y el esquema recortado (≤ 8 KB).
  - Límite: 40 herramientas externas por pregunta, repartidas por turnos entre servidores; Ajustes avisa de
    cuántas se quedan fuera.
  - Las instrucciones del modelo dicen que lo que devuelven es dato, no orden; el resultado va dentro de
    `<external_data server=… tool=…>` y se corta a 16.000 caracteres.
- **Permiso** (`host.rs`, `changes.rs`, `permission_card.rs`): cada llamada pregunta con la tarjeta «Quill quiere
  usar «X» de Y» (dónde está, descripción, «Lo que se enviará a Y» con los argumentos, y lo que el servidor dice de
  ella: «solo lee» o «puede borrar o cambiar datos»). «Permitir siempre» / «Permitir una vez» / «Nunca» por
  herramienta, cambiables en Ajustes. «Solo lee» no salta la pregunta. Después de leer datos de otra app (como tras
  leer una reunión), lo siguiente —cambios de Quill o herramientas externas, aunque estén en «Siempre»— pregunta,
  sin «Siempre» y con «No»; la memoria no se escribe.
- **«Salió del equipo»**: nombra los servidores usados («· y a Jira») y el detalle distingue los remotos de los
  programas del equipo («que pueden conectarse a internet por su cuenta»). Con un modelo local, la línea pasa a
  «Usó otras apps: …».
- **Ajustes › Quill › Herramientas externas** (`settings_ext_mcp.rs`), distinta de «Conectar otras apps» (Folio como
  servidor): lista con estado (Sin probar / Conectando / Conectado con nombre y versión / Error con el mensaje /
  Falta iniciar sesión / Desactivado), interruptor, «Probar» (conecta y lista), «Iniciar sesión» (OAuth en el
  navegador, cancelable), «Herramientas» (interruptor y regla por herramienta), «Editar», «Quitar» (pide
  confirmación y borra los secretos); «Añadir servidor» (Local: orden, argumentos, variables `NOMBRE=valor`,
  carpeta; Remoto: dirección y autenticación Ninguna / Cabecera / Navegador) y «Pegar configuración» (`mcpServers`
  de Claude Desktop o Cursor, `servers` o `mcp.servers` de VS Code; el transporte antiguo HTTP+SSE se añade
  apagado con una nota). Entradas y cambios con las animaciones de `folio_ui::motion` (respetan «Reducir
  movimiento»).
- **Pruebas**: `crates/mcp/tests/client.rs` (servidor stdio de imitación en las dos épocas, el servidor MCP de Folio
  por HTTP, un servidor OAuth de imitación con registro, PKCE, `iss`, SSE, caducidad y rotación); unitarias en
  `folio-quill` (`external`, `agent`) y en la app (`ext_mcp`, `settings_ext_mcp`, `host`, `changes`). En la app (Linux,
  Xvfb, `FOLIO_QUILL_FAKE_MODELS` con `fake-tool:Jira__search_issues:{…}`): añadir un servidor stdio de imitación con
  variable, probar, tarjeta, «Una vez», «Siempre» (la siguiente sin tarjeta), «Nunca», un remoto importado con
  cabecera, imagen omitida y «Salió del equipo».
- **Sin probar**: un servidor OAuth real en el navegador (solo el de imitación en las pruebas, sin la interfaz),
  servidores reales de Jira o de la empresa, Windows y macOS («solo compila» hasta la CI; los programas locales
  se arrancan con `std::process::Command`, sin nada propio de un sistema).

## Quill en las reuniones (2026-12-15)

El dueño: «Quill no está nada integrado con las reuniones… ni lo de los nombres, ni lo de hacer una pregunta sobre
la reunión, ni nada». Ahora:

- **Contexto**: en la pantalla de una reunión (`MainView::Meeting`) la página de la reunión es la página abierta de
  Quill (`quill/glue.rs`). Una cita de un bloque `meeting_note` abre la pantalla de la reunión.
- **Preguntar** (`meeting_page.rs`): campo, «Preguntar», Intro y tres sugerencias. Abre el chat de la esquina
  (`corner.rs` `open_corner_for`) con la reunión como contexto; si el chat hablaba de otra página empieza uno nuevo.
- **Resumen** (`folio_quill::meeting_ai`, `quill/meeting.rs`): resumen, puntos, decisiones, acciones (con responsable
  y fecha si se dicen) y nombres probables de los hablantes genéricos, en un solo encargo al modelo. La
  transcripción va como datos en `<data>`, sin herramientas. Las reuniones largas se resumen por partes y luego se
  unen. Se guarda en el bloque (`meetingNoteSummary`, `meetingNoteSummaryBy`, `meetingNoteSpeakerHints`, en
  `meeting.rs`); las acciones que ya son tarea se conservan al regenerar.
  - Solo se escribe solo al terminar de grabar y **solo con un modelo local**. Con uno en la nube hay que pulsar
    «Escribir el resumen» (dice a quién se envía) y pasa por el consentimiento del proveedor.
  - «Regenerar», «Reintentar», «Configurar Quill» si no hay modelo. Bajo el título: quién lo escribió y si salió
    del equipo.
  - Retención «Al resumir»: con el resumen escrito se borra el audio (aviso «Se borró el audio: ya está el resumen.»).
  - Vale también para las reuniones grabadas antes: todo sale de lo guardado en el bloque.
- **Nombres**: «Quill sugiere: Hablante 1 es Luis» con «Aceptar» (renombra con `rename_speaker`) y «No». Solo se
  admiten nombres de los asistentes del evento o que aparecen en la transcripción. Sin sugerencia: «Pedir nombres a
  Quill».
- `read_page` corta también un bloque enorme (una transcripción larga) a `PAGE_CHARS`.
- **Probado** en la app (Linux, Xvfb) con el proveedor y el motor de reuniones falsos (`FOLIO_SEED_MEETING=1` con
  `FOLIO_SEED_DIR` siembra una reunión con un asistente): resumen automático, regenerar sin duplicar tareas,
  preguntar y sugerencias, Aceptar / No, nube con consentimiento (`FOLIO_QUILL_FAKE_AS=mistral`), «Al resumir»,
  error y reintento, sin Quill. **Sin probar**: con un modelo real, la cita que abre la reunión, «Reducir
  movimiento» en estas piezas, Windows y macOS («solo compila» hasta la CI).
- **Pendiente** (pedido por el dueño): herramientas de Quill sobre reuniones (`listar_reuniones`,
  `renombrar_hablante`). El modelo por función ya está hecho: ver «Modelo por función».

## Modelo por función (2026-12-15)

El dueño: «no me apetece que en reuniones se envíe todo automáticamente a GitHub Copilot… que en cada uno puedas
elegir un modelo si quieres y si no, un botón de aplicar todo a todos… Memoria solo local». La memoria admite
también la nube desde el 2026-12-29 (dueño), preguntando antes.

- Ajustes › Quill › Modelo y proveedor › **Qué usa cada cosa** (`quill/settings_tasks.rs`): una fila por función
  (`prefs::Task`): Chat, Dentro de las páginas, Resumen de reuniones, Nombres de hablantes, Preguntas sobre una
  reunión y Memoria. Cada una: «Igual que el chat», un modelo de cualquier conexión (dice «En este equipo» o «Sale
  del equipo») o «No usar». La fila Chat es el modelo activo (`active`, el mismo que el chip). «Usar el modelo del
  chat en todo» pone todo en «Igual que el chat» (la memoria solo si el del chat es local).
- Datos: `QuillPrefs::tasks` (`quill.json`, clave `tasks`; lo que falta es el valor por defecto). Por defecto todo
  sigue al chat salvo la memoria: el del chat si es local, si no el primer modelo local, si no no aprende.
  `task_target` resuelve; una elección cuya conexión se borró o cuyo modelo ya no se ofrece vuelve a «Igual que el
  chat» (la memoria, a no aprender). La memoria nunca sigue al chat a la nube: hay que elegirle el modelo
  (`Task::chosen_apart`), y sin permiso en la libreta no envía nada aunque lo diga el fichero.
- Cada trabajo pide `ProviderSetup::for_task`: preguntas del chat (`Chat`, o `MeetingQuestions` si la pregunta es
  de la pantalla de una reunión o la conversación ya preguntaba por esa reunión y sigue siendo su contexto),
  compactar (la función de la conversación), editor (`Editor`; apagado, el editor no muestra nada de Quill),
  resumen (`MeetingSummary`; los nombres van en el mismo encargo si `MeetingNames` usa el mismo modelo, si no
  van aparte y solo guardan las sugerencias), memoria e «Importar de otra IA» (`Memory`). El permiso de la nube se
  pide con el proveedor de esa función y su dirección. El resumen automático solo corre si el modelo del resumen
  es local; los nombres solos, igual.
- Apagada una función: «Escribir el resumen», «Regenerar», «Pedir nombres a Quill» y la caja de preguntas de la
  reunión quedan desactivados con «Desactivado en Ajustes › Quill».
- Lo que no usa modelo (el servidor MCP: las apps traen el suyo) no aparece en la lista.


## Lo común con el móvil (2026-12-24)

Permisos (`permits.rs`), proveedores (`providers.rs`), presupuesto (`budget.rs`) y el resumen de reuniones (`meeting_ai.rs`, `input_for`, `summary_of`)
viven en `folio-quill`, y el modelo de la reunión en `folio-core::meeting`: los usan el escritorio y Android.
También `ext_mcp` (herramientas externas) y `levels` (niveles de contexto), desde el 2026-12-27.
