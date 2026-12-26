# Quill: proveedores, motor propio, descargas y recomendaciones de hardware (crates/llm).

net-llm-provider-embedded = Motor do Folio
net-llm-provider-fake = Provedor de teste
net-llm-search-gemini = Google (pelo Gemini)
net-llm-search-claude = a busca do Claude
net-llm-search-fake = a busca de teste

# GitHub Copilot (ACP)
net-llm-copilot-not-installed = Não encontro o GitHub Copilot CLI neste computador. Instale-o e tente de novo.
net-llm-copilot-not-signed-in = O GitHub Copilot não está conectado neste computador. Faça login em Configurações › Quill.
net-llm-copilot-slow = O GitHub Copilot demorou demais para responder.
net-llm-copilot-no-tools = Copilot responde sem as ferramentas de Quill.
net-llm-copilot-refused = O GitHub Copilot não quis responder a esta pergunta.
net-llm-copilot-tempdir = Não foi possível preparar uma pasta temporária para o Copilot.
net-llm-copilot-cannot-open = Não foi possível abrir o GitHub Copilot CLI.
net-llm-copilot-no-node = O GitHub Copilot CLI não conseguiu iniciar: não encontra o Node.js 22 ou mais recente. Instale o Node.js ou instale o Copilot CLI com o Homebrew (“brew install --cask copilot-cli”) e tente de novo.
net-llm-copilot-too-old = Seu Copilot CLI é antigo demais para o Folio. Atualize-o e tente de novo.
net-llm-copilot-closed = O GitHub Copilot CLI foi encerrado sem responder.
net-llm-copilot-garbled = O GitHub Copilot respondeu algo que o Folio não entende.
net-llm-copilot-rate-limit = O GitHub Copilot pede para aguardar: o limite de uso da sua conta foi atingido.
net-llm-copilot-no-model = O GitHub Copilot não oferece esse modelo para sua conta.
net-llm-copilot-error = O GitHub Copilot retornou um erro.
# Texto que Folio envía a Copilot (las etiquetas de la conversación)
net-llm-acp-user = Usuário
net-llm-acp-tool-result = Resultado de uma ferramenta
net-llm-acp-tag-instructions = instrucoes
net-llm-acp-tag-conversation = conversa
net-llm-acp-answer-as-quill = Responda como Quill, apenas com o que estas instruções pedem e sem usar ferramentas.

# Motor de Folio (llama-server)
net-llm-engine-worker-missing = O motor de Quill não está instalado: falta o folio-llm-worker junto do Folio.
net-llm-engine-no-folder = A pasta do Folio não foi encontrada.
net-llm-engine-not-responding = O motor do Folio não responde.
net-llm-engine-bad-order = Comando inválido para o motor.
net-llm-engine-other-model = Outro modelo foi pedido enquanto este carregava.
net-llm-engine-stopped = O motor do Folio parou ao carregar o modelo.
net-llm-engine-garbled = O motor do Folio respondeu algo que não se entende.
net-llm-engine-chat-not-loaded = O modelo de chat não está carregado.
net-llm-engine-wrong-version = O motor do Folio é de outra versão. Reinstale o Folio.
net-llm-engine-rejected = O motor do Folio recusou a solicitação.
net-llm-engine-not-embedding = Esse modelo não serve para a busca por significado.
net-llm-engine-chunk-too-long = Um trecho é longo demais para o modelo de busca.
net-llm-engine-search-rejected = O modelo de busca recusou a solicitação.
net-llm-engine-search-error = O modelo de busca deu um erro.
net-llm-engine-search-garbled = O modelo de busca respondeu algo que não se entende.
net-llm-engine-search-vectors = O modelo de busca retornou vetores que não se encaixam.
net-llm-worker-server-missing = Falta o motor do Folio (llama-server). Reinstale o Folio.
net-llm-worker-model-missing = O arquivo do modelo não foi encontrado. Baixe-o de novo.
net-llm-worker-out-of-memory = Não há memória suficiente para este modelo. Tente um mais leve ou feche outros apps.
net-llm-worker-bad-model = O arquivo do modelo está corrompido ou este motor não o aceita. Baixe-o de novo.
net-llm-worker-gpu = A placa de vídeo deu um erro ao carregar o modelo. Tente atualizar o driver.
net-llm-worker-timeout = O modelo demorou demais para carregar.
net-llm-worker-spawn = Não foi possível iniciar o motor do Folio.
net-llm-worker-other = O motor do Folio foi encerrado ao carregar o modelo.

# Proveedores en la nube y servidores locales
net-llm-provider-timeout = { $label } não respondeu a tempo.
net-llm-provider-cut = A conexão com { $label } caiu antes do fim da resposta.
net-llm-provider-garbled = { $label } retornou uma resposta que não se entende.
net-llm-provider-no-tools = O modelo “{ $model }” de { $label } não pode usar ferramentas.
net-llm-provider-bad-key = A chave não é válida ou não tem permissão.
net-llm-provider-no-credit = { $label } não responde até que a conta tenha saldo ou o pagamento configurado.
net-llm-provider-rate-limit = O provedor está limitando as solicitações; tente daqui a pouco.
net-llm-provider-context = A pergunta e as fontes não cabem no contexto do modelo.
net-llm-provider-no-model = O modelo “{ $model }” não está disponível em { $label }.
net-llm-provider-busy = { $label } está sobrecarregado; tente daqui a pouco.
net-llm-provider-server-error = { $label } retornou um erro (HTTP { $status }).
net-llm-provider-bad-request = { $label } recusou a solicitação (HTTP { $status }).
net-llm-provider-cannot-connect = Não foi possível conectar a { $label }.
net-llm-provider-request-failed = Não foi possível iniciar a solicitação.
net-llm-provider-request-ended = A solicitação terminou de forma inesperada.
net-llm-provider-out-of-resources = { $label } ficou sem recursos e interrompeu a resposta; tente daqui a pouco.
net-llm-gemini-blocked = O Gemini bloqueou a pergunta.
net-llm-gemini-malformed = O Gemini montou uma chamada de ferramenta malformada.
net-llm-gemini-refused = O Gemini não quis responder a esta pergunta.

# Descarga e importación de modelos
net-llm-dl-bad-size = O arquivo não tem o tamanho de { $name } ({ $len } bytes, deveria ter { $expected }): está incompleto ou é outra versão.
net-llm-dl-bad-hash = O arquivo não corresponde ao hash SHA-256 de { $name }: não é o modelo oficial ou está corrompido. Não foi copiado.
net-llm-dl-no-space = Sem espaço: são necessários { $need } MB e restam { $free } MB.
net-llm-dl-cannot-read = Não é possível ler o arquivo: { $why }
net-llm-dl-cannot-create-dir = Não é possível criar a pasta de modelos: { $why }
net-llm-dl-cannot-write-dir = Não é possível gravar na pasta de modelos: { $why }
net-llm-dl-cannot-save = Não foi possível salvar o modelo: { $why }
net-llm-dl-cannot-copy = Não foi possível copiar o modelo: { $why }
net-llm-dl-cannot-read-downloaded = Não foi possível ler o modelo baixado: { $why }
net-llm-dl-bad-checksum = O arquivo baixado não corresponde à soma de verificação; foi excluído.
net-llm-dl-offline = Sem conexão com o servidor de modelos: { $why }
net-llm-dl-server-status = O servidor de modelos respondeu { $status }
net-llm-dl-cut = O download foi interrompido: { $why }
net-llm-dl-cut-at = O download foi interrompido em { $at } de { $total } bytes

# Catálogo de modelos
net-llm-model-gemma-4-12b-it-q4-0 = O melhor com ferramentas; placa de vídeo com 10 GB livres
net-llm-model-qwen3-5-4b-q4-k-m = Leve e rápido; placa de vídeo com 6 GB livres
net-llm-model-gpt-oss-20b-mxfp4 = Grande; placas de 16 GB e sem gravar reuniões
net-llm-model-qwen3-5-0-8b-q8-0 = Mínimo, para testes; não serve para agir
net-llm-model-embeddinggemma-2-q8-0 = Busca por significado (recomendado)
net-llm-model-qwen3-embedding-0-6b-q8-0 = Busca por significado (alternativa)
net-llm-model-vision-label = Para o modelo ver imagens
net-llm-model-vision-name = Visão de { $model }

# Recomendaciones según el equipo
net-llm-hw-gpu-word-unified = memória para a placa de vídeo
net-llm-hw-gpu-word-dedicated = memória livre na placa de vídeo
net-llm-hw-fits = { $mem } de { $what }: { $model } cabe inteiro.
net-llm-hw-ram-only = { $mem } de memória do computador.
net-llm-hw-mem-of = { $mem } de { $what }.
net-llm-hw-no-gpu-unified = Com { $mem } de memória não sobra memória suficiente para a placa de vídeo
net-llm-hw-no-gpu = Sem placa de vídeo utilizável
net-llm-hw-only = Só { $mem } de { $what }
net-llm-hw-no-avx2 = { $why } e o processador não tem AVX2: o modelo ficaria lento demais.
net-llm-hw-background-only = { $why }: o processador pode cuidar da memória e do índice, não do chat. Para conversar, use Ollama, LM Studio ou uma chave.
net-llm-hw-cannot = { $why }; para usar o processador são necessários 16 GB de memória (há { $have }).
net-llm-hw-level-max = { $model } aceita até { $max }.
net-llm-hw-level-gpu = A placa de vídeo não tem memória livre suficiente para este nível com { $model }.
net-llm-hw-level-pc = Seu computador não tem memória livre suficiente para este nível com { $model }.

net-llm-engine-no-reply = O motor do Folio não respondeu.
