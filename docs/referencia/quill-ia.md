# Quill (asistente de IA), contexto, MCP y memoria

Fuente: FEATURES.md §23 (l. 733-920), §24 (921-939), §45 (2005-2171), §49 (2285-2308). Código: `lib\services\ai\`, `lib\session\vault_session_ai.dart`, `workspace_page_ai_*.dart`, `settings_page_ai_section.dart`, `lib\services\mcp\`, `lib\models\quill_*.dart`, `vault_memory_fact.dart`.

## Q1. Activación, consentimiento y proveedores

- **Qué hace**: Quill es una función estable (no beta) con panel de chat; el subtítulo fijo es «Asistente IA» (transparencia EU AI Act). Es un ajuste de la app (cualquier libreta).
- **Opciones y valores por defecto**
  - «Activar Quill» (`aiEnabled`, defecto **false**). La primera vez se pide consentimiento: «¿Activar el asistente IA Quill?» (indica que según el proveedor el contenido puede enviarse a un servicio externo) con «Cancelar» y «Activar Quill» (`hasAcceptedQuillGlobalScope`).
  - Proveedor (`aiProvider`, defecto `none`): Ninguno; Ollama (`http://127.0.0.1:11434`, modelo `llama3.1:8b`) y LM Studio (`http://127.0.0.1:1234`, `local-model`) **solo escritorio**; Quill Cloud (modelo `quill-cloud`, cuesta tinta; solo con sesión y plan con `cloudAi` o tinta comprada); OpenAI (`https://api.openai.com`, `gpt-5.4-mini-2026-03-17`, clave propia); Gemini (endpoint compatible OpenAI, `gemini-1.5-flash`, clave propia); Gemini Nano (solo Android, en el dispositivo). En web, Android e iOS no hay Ollama/LM Studio.
  - Modelo (desplegable con lista obtenida del proveedor y cacheada por proveedor), endpoint, «Clave API», «Timeout (ms)» (defecto 30.000, rango 3.000-120.000), «Ventana de contexto del modelo (tokens)» (defecto 131.072, rango 1.024-2.000.000).
  - «Permitir endpoint remoto» (`aiEndpointMode`: «Solo localhost» defecto / «Hosts remotos permitidos»; pide confirmación «Confirmar endpoint remoto»; solo Ollama y LM Studio).
  - «Abrir app del proveedor de Quill al iniciar Folio» (false).
- **Dónde aparece**: Ajustes > Quill en tres bloques: «Básico» (hero de estado, comparativa Cloud/local, activar, documentación, proveedor, modelo), «Experiencia Quill» y «Avanzado» (colapsado: MCP, ventana de contexto, endpoint, clave, timeout).
- **Reglas y casos límite**: la clave API de IA se guarda en **texto plano en preferencias** (`folio_ai_api_key`) según el código; en el perfil de la nube viaja como secreto cifrado. FEATURES.md dice que Gemini Nano no existe; el código lo incluye. Sin Quill activo, las funciones de IA quedan desactivadas (también en reuniones).
- **Dependencias**: servidor local (Ollama/LM Studio), clave de proveedor o Folio Cloud.
- **Fuente**: §23 l. 733-790; código.
- **En la reescritura**: «Proveedores locales y BYOK» F6; «IA en la nube (tinta)» F7.

## Q2. Experiencia: chat, modos, hilos y panel

- **Qué hace**: panel de chat flotante (escritorio) o hoja (móvil) con hilos, adjuntos, modo Plan y herramientas.
- **Opciones y valores por defecto**
  - Ajustes de experiencia: «Mostrar siempre pensamiento de Quill» (false), «Notas de Quill en vista dividida» (false), «Copilot Quill (experimental)» (false; sugerencias en línea con `Tab`, debounce 900 ms), «Sugerencias proactivas» (true; solo tras transcribir una reunión), `quillToolCallingEnabled` (true; sin interruptor visible en la interfaz según el código).
  - Panel: ancho 380 (dock estrecho 300-420, ancho 340-560, absoluto 280-720), alto 560; plegado (false) = botón flotante con pluma «Mostrar panel de Quill»; modo dividido (columna a la derecha).
  - Modos (`vault_session_ai.dart`): `chat`, `summarize_current`, `append_current`, `replace_current`, `edit_current`, `create_page` (con contenido ya redactado; si no, generador de reserva).
  - Hilos: varios por libreta, selector con búsqueda, nuevo, renombrar (manual o título automático del primer turno), eliminar; se guardan **dentro de la libreta** (viajan con sync y copias, sin límite documentado). Cabecera con subtítulo de contexto («página actual», «N páginas», «desactivado»), barra de tinta bajo la cabecera (en Quill Cloud: «Quedan N gotas de tinta», coste estimado por mensaje, «Comprar tinta»).
  - Instrucciones de Quill: cuatro predefinidas (Quill (Predeterminado), Traductor, Resumidor, Programador) más las del usuario (nueva, editar, ver, eliminar; ids `custom_<ms>`). Prompt bilingüe según idioma. `aiPersona` y `aiCustomSystemPrompt` existen como claves sin interfaz.
  - Modo Plan: interruptor por conversación (efímero, apagado): propuesta editable (sin tocar la libreta), «Ajustar», «Rechazar», «Aprobar y ejecutar» (hasta 28 pasos; el texto aprobado actúa como contrato); confirmación extra solo en la ejecución del plan para `permanently_delete_page` y `empty_trash`. Fuera del plan: bucle de hasta 14 pasos.
  - Deshacer por turno: «Quill hizo N cambios» (solo sesión).
  - Adjuntar: archivos (PDF extraído y truncado a 20.000 caracteres, texto a 12.000, imágenes si el proveedor tiene visión), páginas, selección, nota de reunión (transcripción o transcripción+audio), página actual.
  - Generación de imágenes: icono «Generar imagen» en el compositor o herramienta `generate_image`; siempre se muestra primero en el chat con «Generado por IA» y botón «Insertar en la página»; proveedores Quill Cloud (OpenAI imágenes, coste plano 15 gotas) y OpenAI/compatibles; no Ollama/LM Studio.
  - Comandos de IA (slash, paleta, ventana flotante): resumir, continuar, explicar, action items, lista de tareas, mapa mental, tabla, mejorar redacción, traducir (bilingüe si no hay selección).
- **Dónde aparece**: panel de Quill (sin atajo ni botón en la barra; solo su propio botón/FAB).
- **Reglas y casos límite**: bloques insertados llevan `aiGenerated`. La traducción bilingüe inserta cada bloque traducido tras el original (de abajo a arriba). No hay recuento de tokens para proveedores no Cloud.
- **Dependencias**: según proveedor.
- **Fuente**: §23 l. 591-919; código.
- **En la reescritura**: «Chat Quill, modos y tool calling», «Modo Plan, hilos y contexto `@`», «Generación de imágenes» F6.

## Q3. Contexto con `@` y herramientas

- **Qué hace**: el menú `@` del campo del chat añade contexto: `currentPage`, `page` (páginas concretas, con subfiltro por título), `meetingNote`, `addFile`. Etiqueta de transparencia «Mención de IA - analiza contenido de esta página».
- **Opciones y valores por defecto**: registro de **32 herramientas** (contenido: `create_page`, `append_blocks_to_page`, `replace_page_blocks`, `edit_page_blocks`, `insert_todos`, `insert_tasks`, `translate_page_bilingual`, `get_page_content`; páginas y libretas: `create_folder`, `rename_page`, `move_page`, `reorder_page`, `duplicate_page`, `set_page_emoji`, `add_page_tag`, `remove_page_tag`, `trash_page`, `restore_page`, `permanently_delete_page`, `empty_trash`, `delete_folder_flatten_children`, `search_pages`, `list_children`, `insert_blocks_at_position`, `list_tasks`, `update_task`, `generate_image`; reunión: `meeting_create_bookmark`, `meeting_get_context`, `meeting_generate_prep`, `meeting_generate_checklist`, `meeting_generate_summary`). `create_page` rechaza `blocks` vacío; `create_folder` exige título descriptivo.
- **Dónde aparece**: compositor del chat; el inspector de herramientas es una lista en línea dentro del chat (spinner/✔/✖), no un panel de ventana ni tiene interruptor.
- **Reglas y casos límite**: FEATURES.md lo describe como «panel flotante interactivo».
- **Dependencias**: Quill activado.
- **Fuente**: §23-§24; código.
- **En la reescritura**: «Inspector y explorador de capacidades» F6.

## Q4. Workflows y memoria de la libreta

- **Qué hace**: workflows = plantillas de prompt con `{{variable}}` y versiones; memoria = hechos que se inyectan siempre en el prompt.
- **Opciones y valores por defecto**: workflows (`QuillWorkflow`: id, nombre, versión, plantilla, historial): 4 predefinidos (`quill_wf_prep_meeting`, `quill_wf_weekly_review`, `quill_wf_pending_tasks`, `quill_wf_analyze_project`; no se borran ni se editan libremente); los del usuario son creables; cada edición archiva la versión. Memoria (`VaultMemoryFact`: id, texto, fecha, ámbito temporal/permanente): **solo se guardan cuando el usuario lo pide** («Guardar como hecho» en la respuesta); la IA no escribe hechos; se guardan en preferencias por libreta (no en el payload) y se inyectan siempre (el ámbito solo afecta a la gestión). Páginas de gestión: «Hechos guardados de Quill», «Workflows de Quill». «Explorador de capacidades» lista herramientas y MCP.
- **Dónde aparece**: Ajustes > Quill > Experiencia.
- **Reglas y casos límite**: FEATURES.md dice que Quill «extrae» hechos; el código dice que no.
- **Dependencias**: ninguna.
- **Fuente**: §23 l. 692-703, §49.
- **En la reescritura**: «Workflows y memoria de libreta» F6.

## Q5. Servidor MCP local

- **Qué hace**: expone el registro de herramientas a clientes MCP externos (Claude Desktop, Cursor...). Solo escritorio.
- **Opciones y valores por defecto**: `mcpServerEnabled` **false** (beta); token Bearer persistente generado una vez (no rota); endpoint `http://127.0.0.1:45831/mcp` (ruta `/mcp` del puente de integraciones; FEATURES.md ya no usa puerto propio; el código aún comenta 45833). Botones «Copiar configuración para Cursor» y «Copiar configuración para Claude Desktop» (vía `npx mcp-remote`). Allowlist de lectura **por libreta** (páginas o carpetas; añadir/quitar/vaciar; `mcpReadablePageIds`, esquema de libreta v11). Aprobación por cliente (`mcp:<nombre>`, versión de capacidades `"2"`); revocable en Ajustes > Integraciones.
- **Dónde aparece**: Ajustes > Quill > Avanzado.
- **Reglas y casos límite**: JSON-RPC 2.0 sobre HTTP en `POST /mcp` (`initialize`, `tools/list`, `tools/call`, `ping`); GET/DELETE dan 405; versiones de protocolo 2024-11-05, 2025-03-26, 2025-06-18, 2025-11-25; sin cabecera o token erróneo = 401 y error -32001; solo 127.0.0.1; valida `Origin`. Lectura de página fuera de la allowlist: diálogo «Denegar» / «Permitir solo esta vez» / «Permitir y recordar»; las páginas creadas vía herramientas se añaden solas; `search_pages` omite fragmentos de páginas no legibles; en bloques de medios las rutas locales se sustituyen por `[local-attachment]`. Un cambio de versión de capacidades obliga a re-aprobar. No se puede usar como conector personalizado de Claude (exige HTTPS público).
- **Dependencias**: ninguna externa (Node/npx para Claude Desktop).
- **Fuente**: §45.
- **En la reescritura**: «Servidor MCP local» F6 («allowlist y aprobación por cliente»). El plan fija el puerto del puente en 45831: coincide.
