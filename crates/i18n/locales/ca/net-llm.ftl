# Quill: proveedores, motor propio, descargas y recomendaciones de hardware (crates/llm).

net-llm-provider-embedded = Motor de Folio
net-llm-provider-fake = Proveïdor de prova
net-llm-search-gemini = Google (per Gemini)
net-llm-search-claude = la cerca de Claude
net-llm-search-fake = la cerca de prova

# GitHub Copilot (ACP)
net-llm-copilot-not-installed = No trobo GitHub Copilot CLI en aquest equip. Instal·la'l i torna-ho a provar.
net-llm-copilot-not-signed-in = GitHub Copilot no té la sessió iniciada en aquest equip. Inicia la sessió a Configuració › Quill.
net-llm-copilot-slow = GitHub Copilot ha trigat massa a respondre.
net-llm-copilot-no-tools = Copilot respon sense les eines de Quill.
net-llm-copilot-refused = GitHub Copilot no ha volgut respondre aquesta pregunta.
net-llm-copilot-tempdir = No s'ha pogut preparar una carpeta temporal per a Copilot.
net-llm-copilot-cannot-open = No s'ha pogut obrir GitHub Copilot CLI.
net-llm-copilot-no-node = GitHub Copilot CLI no ha pogut arrencar: no troba Node.js 22 o posterior. Instal·la Node.js o instal·la Copilot CLI amb Homebrew («brew install --cask copilot-cli») i torna-ho a provar.
net-llm-copilot-too-old = El teu Copilot CLI és massa antic per a Folio. Actualitza'l i torna-ho a provar.
net-llm-copilot-closed = GitHub Copilot CLI s'ha tancat sense respondre.
net-llm-copilot-garbled = GitHub Copilot ha respost una cosa que Folio no entén.
net-llm-copilot-rate-limit = GitHub Copilot demana esperar: s'ha arribat al límit d'ús del teu compte.
net-llm-copilot-no-model = GitHub Copilot no ofereix aquest model al teu compte.
net-llm-copilot-error = GitHub Copilot ha retornat un error.
# Texto que Folio envía a Copilot (las etiquetas de la conversación)
net-llm-acp-user = Usuari
net-llm-acp-tool-result = Resultat d'una eina
net-llm-acp-tag-instructions = instruccions
net-llm-acp-tag-conversation = conversa
net-llm-acp-answer-as-quill = Respon com a Quill, només amb el que demanen aquestes instruccions i sense fer servir eines.

# Motor de Folio (llama-server)
net-llm-engine-worker-missing = El motor de Quill no està instal·lat: falta folio-llm-worker al costat de Folio.
net-llm-engine-no-folder = No es troba la carpeta de Folio.
net-llm-engine-not-responding = El motor de Folio no respon.
net-llm-engine-bad-order = Ordre no vàlida per al motor.
net-llm-engine-other-model = S'ha demanat un altre model mentre es carregava aquest.
net-llm-engine-stopped = El motor de Folio s'ha aturat en carregar el model.
net-llm-engine-garbled = El motor de Folio ha respost una cosa que no s'entén.
net-llm-engine-chat-not-loaded = El model de xat no està carregat.
net-llm-engine-wrong-version = El motor de Folio és d'una altra versió. Torna a instal·lar Folio.
net-llm-engine-rejected = El motor de Folio ha rebutjat la petició.
net-llm-engine-not-embedding = Aquest model no serveix per a la cerca per significat.
net-llm-engine-chunk-too-long = Un fragment és massa llarg per al model de cerca.
net-llm-engine-search-rejected = El model de cerca ha rebutjat la petició.
net-llm-engine-search-error = El model de cerca ha donat un error.
net-llm-engine-search-garbled = El model de cerca ha respost una cosa que no s'entén.
net-llm-engine-search-vectors = El model de cerca ha retornat vectors que no encaixen.
net-llm-worker-server-missing = Falta el motor de Folio (llama-server). Torna a instal·lar Folio.
net-llm-worker-model-missing = No es troba el fitxer del model. Torna'l a baixar.
net-llm-worker-out-of-memory = No hi ha prou memòria per a aquest model. Prova'n un de més lleuger o tanca altres aplicacions.
net-llm-worker-bad-model = El fitxer del model està malmès o aquest motor no l'admet. Torna'l a baixar.
net-llm-worker-gpu = La targeta gràfica ha donat un error en carregar el model. Prova d'actualitzar-ne el controlador.
net-llm-worker-timeout = El model ha trigat massa a carregar-se.
net-llm-worker-spawn = No s'ha pogut iniciar el motor de Folio.
net-llm-worker-other = El motor de Folio s'ha tancat en carregar el model.

# Proveedores en la nube y servidores locales
net-llm-provider-timeout = { $label } no ha respost a temps.
net-llm-provider-cut = S'ha tallat la connexió amb { $label } abans d'acabar la resposta.
net-llm-provider-garbled = { $label } ha retornat una resposta que no s'entén.
net-llm-provider-no-tools = El model «{ $model }» de { $label } no pot fer servir eines.
net-llm-provider-bad-key = La clau no és vàlida o no té permís.
net-llm-provider-no-credit = { $label } no respon fins que el compte tingui saldo o el pagament configurat.
net-llm-provider-rate-limit = El proveïdor limita les peticions; torna-ho a provar d'aquí a un moment.
net-llm-provider-context = La pregunta i les fonts no caben al context del model.
net-llm-provider-no-model = El model «{ $model }» no està disponible a { $label }.
net-llm-provider-busy = { $label } està saturat; torna-ho a provar d'aquí a un moment.
net-llm-provider-server-error = { $label } ha retornat un error (HTTP { $status }).
net-llm-provider-bad-request = { $label } ha rebutjat la petició (HTTP { $status }).
net-llm-provider-cannot-connect = No s'ha pogut connectar amb { $label }.
net-llm-provider-request-failed = No s'ha pogut començar la petició.
net-llm-provider-request-ended = La petició ha acabat de manera inesperada.
net-llm-provider-out-of-resources = { $label } s'ha quedat sense recursos i ha tallat la resposta; torna-ho a provar d'aquí a un moment.
net-llm-gemini-blocked = Gemini ha bloquejat la pregunta.
net-llm-gemini-malformed = Gemini ha preparat una crida a una eina mal formada.
net-llm-gemini-refused = Gemini no ha volgut respondre aquesta pregunta.

# Descarga e importación de modelos
net-llm-dl-bad-size = El fitxer no té la mida de { $name } ({ $len } bytes i n'hauria de tenir { $expected }): està incomplet o és una altra versió.
net-llm-dl-bad-hash = El fitxer no coincideix amb l'empremta SHA-256 de { $name }: no és el model oficial o està malmès. No s'ha copiat.
net-llm-dl-no-space = No hi ha espai: calen { $need } MB i en queden { $free } MB.
net-llm-dl-cannot-read = No es pot llegir el fitxer: { $why }
net-llm-dl-cannot-create-dir = No es pot crear la carpeta de models: { $why }
net-llm-dl-cannot-write-dir = No es pot escriure a la carpeta de models: { $why }
net-llm-dl-cannot-save = No s'ha pogut desar el model: { $why }
net-llm-dl-cannot-copy = No s'ha pogut copiar el model: { $why }
net-llm-dl-cannot-read-downloaded = No s'ha pogut llegir el model baixat: { $why }
net-llm-dl-bad-checksum = El fitxer baixat no coincideix amb la suma de control; s'ha esborrat.
net-llm-dl-offline = Sense connexió amb el servidor de models: { $why }
net-llm-dl-server-status = El servidor de models ha respost { $status }
net-llm-dl-cut = La baixada s'ha tallat: { $why }
net-llm-dl-cut-at = La baixada s'ha tallat a { $at } de { $total } bytes

# Catálogo de modelos
net-llm-model-gemma-4-12b-it-q4-0 = El millor amb eines; targeta gràfica amb 10 GB lliures
net-llm-model-qwen3-5-4b-q4-k-m = Lleuger i ràpid; targeta gràfica amb 6 GB lliures
net-llm-model-gpt-oss-20b-mxfp4 = Gran; targetes de 16 GB i sense gravar reunions
net-llm-model-qwen3-5-0-8b-q8-0 = Mínim, per a proves; no serveix per actuar
net-llm-model-embeddinggemma-2-q8-0 = Cerca per significat (recomanat)
net-llm-model-qwen3-embedding-0-6b-q8-0 = Cerca per significat (alternativa)
net-llm-model-vision-label = Perquè el model vegi imatges
net-llm-model-vision-name = Visió de { $model }

# Recomendaciones según el equipo
net-llm-hw-gpu-word-unified = memòria per a la gràfica
net-llm-hw-gpu-word-dedicated = memòria lliure a la targeta gràfica
net-llm-hw-fits = { $mem } de { $what }: hi cap { $model } sencer.
net-llm-hw-ram-only = { $mem } de memòria de l'equip.
net-llm-hw-mem-of = { $mem } de { $what }.
net-llm-hw-no-gpu-unified = Amb { $mem } de memòria no en queda prou per a la gràfica
net-llm-hw-no-gpu = Sense targeta gràfica que serveixi
net-llm-hw-only = Només { $mem } de { $what }
net-llm-hw-no-avx2 = { $why } i el processador no té AVX2: el model aniria massa lent.
net-llm-hw-background-only = { $why }: el processador es pot encarregar de la memòria i de l'índex, no del xat. Per xatejar fes servir Ollama, LM Studio o una clau.
net-llm-hw-cannot = { $why }; per fer servir el processador calen 16 GB de memòria (n'hi ha { $have }).
net-llm-hw-level-max = { $model } admet fins a { $max }.
net-llm-hw-level-gpu = La targeta gràfica no té prou memòria lliure per a aquest nivell amb { $model }.
net-llm-hw-level-pc = L'equip no té prou memòria lliure per a aquest nivell amb { $model }.

net-llm-engine-no-reply = El motor de Folio no ha respost.
