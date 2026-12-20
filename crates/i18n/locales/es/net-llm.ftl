# Quill: proveedores, motor propio, descargas y recomendaciones de hardware (crates/llm).

net-llm-provider-embedded = Motor de Folio
net-llm-provider-fake = Proveedor de prueba
net-llm-search-gemini = Google (por Gemini)
net-llm-search-claude = la búsqueda de Claude
net-llm-search-fake = la búsqueda de prueba

# GitHub Copilot (ACP)
net-llm-copilot-not-installed = No encuentro GitHub Copilot CLI en este equipo. Instálalo y vuelve a intentarlo.
net-llm-copilot-not-signed-in = GitHub Copilot no tiene la sesión iniciada en este equipo. Inicia sesión en Ajustes › Quill.
net-llm-copilot-slow = GitHub Copilot tardó demasiado en responder.
net-llm-copilot-no-tools = Copilot responde sin las herramientas de Quill.
net-llm-copilot-refused = GitHub Copilot no quiso responder a esta pregunta.
net-llm-copilot-tempdir = No se pudo preparar una carpeta temporal para Copilot.
net-llm-copilot-cannot-open = No se pudo abrir GitHub Copilot CLI.
net-llm-copilot-no-node = GitHub Copilot CLI no pudo arrancar: no encuentra Node.js 22 o posterior. Instala Node.js o instala Copilot CLI con Homebrew («brew install --cask copilot-cli») y vuelve a intentarlo.
net-llm-copilot-too-old = Tu Copilot CLI es demasiado antiguo para Folio. Actualízalo y vuelve a intentarlo.
net-llm-copilot-closed = GitHub Copilot CLI se cerró sin responder.
net-llm-copilot-garbled = GitHub Copilot respondió algo que Folio no entiende.
net-llm-copilot-rate-limit = GitHub Copilot pide esperar: se llegó al límite de uso de tu cuenta.
net-llm-copilot-no-model = GitHub Copilot no ofrece ese modelo a tu cuenta.
net-llm-copilot-error = GitHub Copilot devolvió un error.
# Texto que Folio envía a Copilot (las etiquetas de la conversación)
net-llm-acp-user = Usuario
net-llm-acp-tool-result = Resultado de una herramienta
net-llm-acp-tag-instructions = instrucciones
net-llm-acp-tag-conversation = conversacion
net-llm-acp-answer-as-quill = Responde como Quill, solo con lo que piden estas instrucciones y sin usar herramientas.

# Motor de Folio (llama-server)
net-llm-engine-worker-missing = El motor de Quill no está instalado: falta folio-llm-worker junto a Folio.
net-llm-engine-no-folder = No se encuentra la carpeta de Folio.
net-llm-engine-not-responding = El motor de Folio no responde.
net-llm-engine-bad-order = Orden no válida para el motor.
net-llm-engine-other-model = Se pidió otro modelo mientras se cargaba este.
net-llm-engine-stopped = El motor de Folio se detuvo al cargar el modelo.
net-llm-engine-garbled = El motor de Folio respondió algo que no se entiende.
net-llm-engine-chat-not-loaded = El modelo de chat no está cargado.
net-llm-engine-wrong-version = El motor de Folio es de otra versión. Vuelve a instalar Folio.
net-llm-engine-rejected = El motor de Folio rechazó la petición.
net-llm-engine-not-embedding = Ese modelo no sirve para la búsqueda por significado.
net-llm-engine-chunk-too-long = Un fragmento es demasiado largo para el modelo de búsqueda.
net-llm-engine-search-rejected = El modelo de búsqueda rechazó la petición.
net-llm-engine-search-error = El modelo de búsqueda dio un error.
net-llm-engine-search-garbled = El modelo de búsqueda respondió algo que no se entiende.
net-llm-engine-search-vectors = El modelo de búsqueda devolvió vectores que no encajan.
net-llm-worker-server-missing = Falta el motor de Folio (llama-server). Vuelve a instalar Folio.
net-llm-worker-model-missing = No se encuentra el fichero del modelo. Descárgalo de nuevo.
net-llm-worker-out-of-memory = No hay memoria suficiente para este modelo. Prueba uno más ligero o cierra otras aplicaciones.
net-llm-worker-bad-model = El fichero del modelo está dañado o este motor no lo admite. Descárgalo de nuevo.
net-llm-worker-gpu = La tarjeta gráfica dio un error al cargar el modelo. Prueba a actualizar su controlador.
net-llm-worker-timeout = El modelo tardó demasiado en cargar.
net-llm-worker-spawn = No se pudo iniciar el motor de Folio.
net-llm-worker-other = El motor de Folio se cerró al cargar el modelo.

# Proveedores en la nube y servidores locales
net-llm-provider-timeout = { $label } no respondió a tiempo.
net-llm-provider-cut = Se cortó la conexión con { $label } antes de terminar la respuesta.
net-llm-provider-garbled = { $label } devolvió una respuesta que no se entiende.
net-llm-provider-no-tools = El modelo «{ $model }» de { $label } no puede usar herramientas.
net-llm-provider-bad-key = La clave no es válida o no tiene permiso.
net-llm-provider-no-credit = { $label } no responde hasta que la cuenta tenga saldo o el pago configurado.
net-llm-provider-rate-limit = El proveedor limita las peticiones; prueba dentro de un momento.
net-llm-provider-context = La pregunta y las fuentes no caben en el contexto del modelo.
net-llm-provider-no-model = El modelo «{ $model }» no está disponible en { $label }.
net-llm-provider-busy = { $label } está saturado; prueba dentro de un momento.
net-llm-provider-server-error = { $label } devolvió un error (HTTP { $status }).
net-llm-provider-bad-request = { $label } rechazó la petición (HTTP { $status }).
net-llm-provider-cannot-connect = No se pudo conectar con { $label }.
net-llm-provider-request-failed = No se pudo empezar la petición.
net-llm-provider-request-ended = La petición terminó de forma inesperada.
net-llm-provider-out-of-resources = { $label } se quedó sin recursos y cortó la respuesta; prueba dentro de un momento.
net-llm-gemini-blocked = Gemini bloqueó la pregunta.
net-llm-gemini-malformed = Gemini preparó una llamada a una herramienta mal formada.
net-llm-gemini-refused = Gemini no quiso responder a esta pregunta.

# Descarga e importación de modelos
net-llm-dl-bad-size = El fichero no tiene el tamaño de { $name } ({ $len } bytes y debería tener { $expected }): está incompleto o es otra versión.
net-llm-dl-bad-hash = El fichero no coincide con la huella SHA-256 de { $name }: no es el modelo oficial o está dañado. No se ha copiado.
net-llm-dl-no-space = No hay espacio: hacen falta { $need } MB y quedan { $free } MB.
net-llm-dl-cannot-read = No se puede leer el fichero: { $why }
net-llm-dl-cannot-create-dir = No se puede crear la carpeta de modelos: { $why }
net-llm-dl-cannot-write-dir = No se puede escribir en la carpeta de modelos: { $why }
net-llm-dl-cannot-save = No se pudo guardar el modelo: { $why }
net-llm-dl-cannot-copy = No se pudo copiar el modelo: { $why }
net-llm-dl-cannot-read-downloaded = No se pudo leer el modelo descargado: { $why }
net-llm-dl-bad-checksum = El fichero descargado no coincide con su suma de control; se ha borrado.
net-llm-dl-offline = Sin conexión con el servidor de modelos: { $why }
net-llm-dl-server-status = El servidor de modelos respondió { $status }
net-llm-dl-cut = La descarga se cortó: { $why }
net-llm-dl-cut-at = La descarga se cortó en { $at } de { $total } bytes

# Catálogo de modelos
net-llm-model-gemma-4-12b-it-q4-0 = El mejor con herramientas; tarjeta gráfica con 10 GB libres
net-llm-model-qwen3-5-4b-q4-k-m = Ligero y rápido; tarjeta gráfica con 6 GB libres
net-llm-model-gpt-oss-20b-mxfp4 = Grande; tarjetas de 16 GB y sin grabar reuniones
net-llm-model-qwen3-5-0-8b-q8-0 = Mínimo, para pruebas; no sirve para actuar
net-llm-model-embeddinggemma-2-q8-0 = Búsqueda por significado (recomendado)
net-llm-model-qwen3-embedding-0-6b-q8-0 = Búsqueda por significado (alternativa)
net-llm-model-vision-label = Para que el modelo vea imágenes
net-llm-model-vision-name = Visión de { $model }

# Recomendaciones según el equipo
net-llm-hw-gpu-word-unified = memoria para la gráfica
net-llm-hw-gpu-word-dedicated = memoria libre en la tarjeta gráfica
net-llm-hw-fits = { $mem } de { $what }: cabe { $model } entero.
net-llm-hw-ram-only = { $mem } de memoria del equipo.
net-llm-hw-mem-of = { $mem } de { $what }.
net-llm-hw-no-gpu-unified = Con { $mem } de memoria no queda bastante memoria para la gráfica
net-llm-hw-no-gpu = Sin tarjeta gráfica que sirva
net-llm-hw-only = Solo { $mem } de { $what }
net-llm-hw-no-avx2 = { $why } y el procesador no tiene AVX2: el modelo iría demasiado lento.
net-llm-hw-background-only = { $why }: el procesador puede encargarse de la memoria y del índice, no del chat. Para chatear usa Ollama, LM Studio o una clave.
net-llm-hw-cannot = { $why }; para usar el procesador hacen falta 16 GB de memoria (hay { $have }).
net-llm-hw-level-max = { $model } admite hasta { $max }.
net-llm-hw-level-gpu = La tarjeta gráfica no tiene memoria libre suficiente para este nivel con { $model }.
net-llm-hw-level-pc = Tu equipo no tiene memoria libre suficiente para este nivel con { $model }.

net-llm-engine-no-reply = El motor de Folio no respondió.
