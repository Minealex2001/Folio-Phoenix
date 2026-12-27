# Quill: proveedores, motor propio, descargas y recomendaciones de hardware (crates/llm).

net-llm-provider-embedded = Motor de Folio
net-llm-provider-fake = Provedor de proba
net-llm-search-gemini = Google (por Gemini)
net-llm-search-claude = a busca de Claude
net-llm-search-fake = a busca de proba

# GitHub Copilot (ACP)
net-llm-copilot-not-installed = Non atopo GitHub Copilot CLI neste equipo. Instálao e téntao de novo.
net-llm-copilot-not-signed-in = GitHub Copilot non ten a sesión iniciada neste equipo. Inicia sesión en Axustes › Quill.
net-llm-copilot-slow = GitHub Copilot tardou demasiado en responder.
net-llm-copilot-no-tools = Copilot responde sen as ferramentas de Quill.
net-llm-copilot-refused = GitHub Copilot non quixo responder a esta pregunta.
net-llm-copilot-tempdir = Non se puido preparar un cartafol temporal para Copilot.
net-llm-copilot-cannot-open = Non se puido abrir GitHub Copilot CLI.
net-llm-copilot-no-node = GitHub Copilot CLI non puido arrincar: non atopa Node.js 22 ou posterior. Instala Node.js ou instala Copilot CLI con Homebrew («brew install --cask copilot-cli») e téntao de novo.
net-llm-copilot-too-old = O teu Copilot CLI é demasiado antigo para Folio. Actualízao e téntao de novo.
net-llm-copilot-closed = GitHub Copilot CLI pechouse sen responder.
net-llm-copilot-garbled = GitHub Copilot respondeu algo que Folio non entende.
net-llm-copilot-rate-limit = GitHub Copilot pide agardar: chegouse ao límite de uso da túa conta.
net-llm-copilot-no-model = GitHub Copilot non ofrece ese modelo á túa conta.
net-llm-copilot-error = GitHub Copilot devolveu un erro.
# Texto que Folio envía a Copilot (las etiquetas de la conversación)
net-llm-acp-user = Usuario
net-llm-acp-tool-result = Resultado dunha ferramenta
net-llm-acp-tag-instructions = instrucions
net-llm-acp-tag-conversation = conversa
net-llm-acp-answer-as-quill = Responde como Quill, só co que piden estas instrucións e sen usar ferramentas.

# Motor de Folio (llama-server)
net-llm-engine-worker-missing = O motor de Quill non está instalado: falta folio-llm-worker xunto a Folio.
net-llm-engine-no-folder = Non se atopa o cartafol de Folio.
net-llm-engine-not-responding = O motor de Folio non responde.
net-llm-engine-bad-order = Orde non válida para o motor.
net-llm-engine-other-model = Pediuse outro modelo mentres se cargaba este.
net-llm-engine-stopped = O motor de Folio detívose ao cargar o modelo.
net-llm-engine-garbled = O motor de Folio respondeu algo que non se entende.
net-llm-engine-chat-not-loaded = O modelo de chat non está cargado.
net-llm-engine-wrong-version = O motor de Folio é doutra versión. Volve instalar Folio.
net-llm-engine-rejected = O motor de Folio rexeitou a petición.
net-llm-engine-not-embedding = Ese modelo non serve para a busca por significado.
net-llm-engine-chunk-too-long = Un fragmento é demasiado longo para o modelo de busca.
net-llm-engine-search-rejected = O modelo de busca rexeitou a petición.
net-llm-engine-search-error = O modelo de busca deu un erro.
net-llm-engine-search-garbled = O modelo de busca respondeu algo que non se entende.
net-llm-engine-search-vectors = O modelo de busca devolveu vectores que non encaixan.
net-llm-worker-server-missing = Falta o motor de Folio (llama-server). Volve instalar Folio.
net-llm-worker-model-missing = Non se atopa o ficheiro do modelo. Descárgao de novo.
net-llm-worker-out-of-memory = Non hai memoria abonda para este modelo. Proba un máis lixeiro ou pecha outras aplicacións.
net-llm-worker-bad-model = O ficheiro do modelo está danado ou este motor non o admite. Descárgao de novo.
net-llm-worker-gpu = A tarxeta gráfica deu un erro ao cargar o modelo. Proba a actualizar o seu controlador.
net-llm-worker-timeout = O modelo tardou demasiado en cargar.
net-llm-worker-spawn = Non se puido iniciar o motor de Folio.
net-llm-worker-other = O motor de Folio pechouse ao cargar o modelo.

# Proveedores en la nube y servidores locales
net-llm-provider-timeout = { $label } non respondeu a tempo.
net-llm-provider-cut = Cortouse a conexión con { $label } antes de rematar a resposta.
net-llm-provider-garbled = { $label } devolveu unha resposta que non se entende.
net-llm-provider-no-tools = O modelo «{ $model }» de { $label } non pode usar ferramentas.
net-llm-provider-bad-key = A clave non é válida ou non ten permiso.
net-llm-provider-no-credit = { $label } non responde ata que a conta teña saldo ou o pagamento configurado.
net-llm-provider-rate-limit = O provedor limita as peticións; proba dentro dun momento.
net-llm-provider-context = A pregunta e as fontes non caben no contexto do modelo.
net-llm-provider-no-model = O modelo «{ $model }» non está dispoñible en { $label }.
net-llm-provider-busy = { $label } está saturado; proba dentro dun momento.
net-llm-provider-server-error = { $label } devolveu un erro (HTTP { $status }).
net-llm-provider-bad-request = { $label } rexeitou a petición (HTTP { $status }).
net-llm-provider-cannot-connect = Non se puido conectar con { $label }.
net-llm-provider-request-failed = Non se puido comezar a petición.
net-llm-provider-request-ended = A petición rematou de forma inesperada.
net-llm-provider-out-of-resources = { $label } quedou sen recursos e cortou a resposta; proba dentro dun momento.
net-llm-gemini-blocked = Gemini bloqueou a pregunta.
net-llm-gemini-malformed = Gemini preparou unha chamada a unha ferramenta mal formada.
net-llm-gemini-refused = Gemini non quixo responder a esta pregunta.

# Descarga e importación de modelos
net-llm-dl-bad-size = O ficheiro non ten o tamaño de { $name } ({ $len } bytes e debería ter { $expected }): está incompleto ou é outra versión.
net-llm-dl-bad-hash = O ficheiro non coincide coa pegada SHA-256 de { $name }: non é o modelo oficial ou está danado. Non se copiou.
net-llm-dl-no-space = Non hai espazo: fan falta { $need } MB e quedan { $free } MB.
net-llm-dl-cannot-read = Non se pode ler o ficheiro: { $why }
net-llm-dl-cannot-create-dir = Non se pode crear o cartafol de modelos: { $why }
net-llm-dl-cannot-write-dir = Non se pode escribir no cartafol de modelos: { $why }
net-llm-dl-cannot-save = Non se puido gardar o modelo: { $why }
net-llm-dl-cannot-copy = Non se puido copiar o modelo: { $why }
net-llm-dl-cannot-read-downloaded = Non se puido ler o modelo descargado: { $why }
net-llm-dl-bad-checksum = O ficheiro descargado non coincide coa súa suma de control; borrouse.
net-llm-dl-offline = Sen conexión co servidor de modelos: { $why }
net-llm-dl-server-status = O servidor de modelos respondeu { $status }
net-llm-dl-cut = A descarga cortouse: { $why }
net-llm-dl-cut-at = A descarga cortouse en { $at } de { $total } bytes

# Catálogo de modelos
net-llm-model-gemma-4-12b-it-q4-0 = O mellor con ferramentas; tarxeta gráfica con 10 GB libres
net-llm-model-qwen3-5-4b-q4-k-m = Lixeiro e rápido; tarxeta gráfica con 6 GB libres
net-llm-model-gpt-oss-20b-mxfp4 = Grande; tarxetas de 16 GB e sen gravar reunións
net-llm-model-qwen3-5-0-8b-q8-0 = Mínimo, para probas; non serve para actuar
net-llm-model-embeddinggemma-2-q8-0 = Busca por significado (recomendado)
net-llm-model-qwen3-embedding-0-6b-q8-0 = Busca por significado (alternativa)
net-llm-model-vision-label = Para que o modelo vexa imaxes
net-llm-model-vision-name = Visión de { $model }

# Recomendaciones según el equipo
net-llm-hw-gpu-word-unified = memoria para a gráfica
net-llm-hw-gpu-word-dedicated = memoria libre na tarxeta gráfica
net-llm-hw-fits = { $mem } de { $what }: cabe { $model } enteiro.
net-llm-hw-ram-only = { $mem } de memoria do equipo.
net-llm-hw-mem-of = { $mem } de { $what }.
net-llm-hw-no-gpu-unified = Con { $mem } de memoria non queda memoria abonda para a gráfica
net-llm-hw-no-gpu = Sen tarxeta gráfica que sirva
net-llm-hw-only = Só { $mem } de { $what }
net-llm-hw-no-avx2 = { $why } e o procesador non ten AVX2: o modelo iría demasiado lento.
net-llm-hw-background-only = { $why }: o procesador pode encargarse da memoria e do índice, non do chat. Para conversar usa Ollama, LM Studio ou unha clave.
net-llm-hw-cannot = { $why }; para usar o procesador fan falta 16 GB de memoria (hai { $have }).
net-llm-hw-level-max = { $model } admite ata { $max }.
net-llm-hw-level-gpu = A tarxeta gráfica non ten memoria libre abonda para este nivel con { $model }.
net-llm-hw-level-pc = O teu equipo non ten memoria libre abonda para este nivel con { $model }.

net-llm-engine-no-reply = O motor de Folio non respondeu.
