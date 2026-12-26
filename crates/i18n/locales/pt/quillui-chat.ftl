# Quill: interfaz.

quillui-chat-temp-banner = Temporário: não é salvo nem usa a memória, e é apagado ao fechar.
quillui-chat-handoff = Continuada do painel, junto a “{ $title }”. A página continua sendo o contexto.
quillui-chat-handoff-drop = Remover a página
quillui-chat-handoff-drop-tip = Perguntar ao caderno inteiro, sem esta página como contexto
quillui-chat-open-notebook = Abra um caderno
quillui-chat-open-notebook-desc = Quill responde sobre o caderno aberto.
quillui-chat-locked = O caderno está bloqueado
quillui-chat-locked-desc = Desbloqueie para perguntar. Quill não lê nada enquanto ele está bloqueado.
quillui-chat-turn-on = Ligar Quill
quillui-chat-off = Quill está desligado
quillui-chat-off-desc = Com Quill desligado, nenhum modelo é carregado e o caderno não é indexado.
quillui-chat-gate-engine = Usar um deste computador
quillui-chat-gate-server = Ollama ou LM Studio
quillui-chat-gate-key = Usar minha chave
quillui-chat-needs-model = Quill precisa de um modelo
quillui-chat-needs-model-desc = Escolha com o que ele pensa: um modelo neste computador (privado, sem instalar nada) ou sua chave de um provedor.
quillui-chat-needs-key-desc = Escolha um provedor e coloque sua chave.
quillui-chat-hello = Como posso ajudar?
quillui-chat-ask-anything = Pergunte o que quiser sobre “{ $name }”. Quill busca nas suas páginas, tarefas, reuniões e eventos, e diz de onde tirou.
quillui-chat-preparing = Preparando a resposta…
quillui-chat-no-sources = Quill só responde com o que há no caderno. Tente outras palavras ou adicione a nota.
quillui-chat-cut = A resposta foi cortada: o modelo atingiu o limite de tamanho.
quillui-chat-stopped = Interrompido. Você pode continuar perguntando.
quillui-chat-web-opens = Abre no navegador.
quillui-chat-save-as-page = Salvar como página
quillui-chat-google-suggest = Sugestão de pesquisa do Google. Abre no navegador.
quillui-chat-with-image = com a imagem
quillui-chat-with-images = com as imagens
quillui-chat-and-what = e { $what }
quillui-chat-used-apps = Usou outros apps: { $apps }
quillui-chat-left-what = Saiu do computador: { $what }
quillui-chat-web-search = a pesquisa em { $engines }
quillui-chat-web-pages = { $count ->
        [one] 1 site
       *[other] { $count } sites
    }
quillui-chat-join-2 = { $a } e { $b }
quillui-chat-eg-who-local = { $provider } neste computador
quillui-chat-eg-who-network = um servidor da sua rede ({ $host })
quillui-chat-eg-via = Foi para { $host }, um endereço que você colocou no lugar do oficial de { $provider }.
quillui-chat-eg-sent-summary = Sua pergunta, as últimas desta conversa e um resumo das anteriores.
quillui-chat-eg-sent-all = Sua pergunta e as anteriores desta conversa.
quillui-chat-eg-compacted = Para caber, antes enviou as { $n } mensagens mais antigas para serem resumidas.
quillui-chat-eg-passages = { $count ->
        [0] Nenhum trecho do caderno (não encontrou nada sobre isso).
        [one] 1 trecho deste caderno.
       *[other] { $count } trechos deste caderno, não o caderno inteiro.
    }
quillui-chat-eg-open-page = Parte da página aberta.
quillui-chat-eg-attached = { $count ->
        [one] Parte da página que você adicionou.
       *[other] Parte das { $count } páginas que você adicionou.
    }
quillui-chat-eg-images = { $count ->
        [one] A imagem que você anexou.
       *[other] As { $count } imagens que você anexou.
    }
quillui-chat-eg-read = { $count ->
        [0] A pergunta não saiu dele.
        [one] A pergunta e o trecho lido não saíram dele.
       *[other] A pergunta e os { $count } trechos lidos não saíram dele.
    }
quillui-chat-eg-local-ran = O modelo ({ $model }) foi executado neste computador. { $read }
quillui-chat-eg-model-local = local
quillui-chat-eg-ext-remote = { $aside ->
        [yes] E, à parte, o que você permitiu enviar para { $names } (servidores remotos).
       *[no] O que você permitiu enviar para { $names } (servidores remotos).
    }
quillui-chat-eg-ext-local = { $aside ->
        [yes] E, à parte, o que você permitiu enviar para { $names } (programas deste computador, que podem se conectar à internet por conta própria).
       *[no] O que você permitiu enviar para { $names } (programas deste computador, que podem se conectar à internet por conta própria).
    }
quillui-chat-eg-search = { $aside ->
        [yes] E, à parte, as palavras que Quill pesquisou, para { $engines } (o buscador que você escolheu).
       *[no] As palavras que Quill pesquisou, para { $engines } (o buscador que você escolheu).
    }
quillui-chat-eg-web-pages = { $count ->
        [one] O pedido de 1 site que Quill leu (só o endereço; nada seu é enviado).
       *[other] Os pedidos de { $count } sites que Quill leu (só os endereços; nada seu é enviado).
    }
quillui-chat-eg-title-left = O que saiu, para { $who }:
quillui-chat-eg-title = O que saiu:
quillui-chat-eg-foot = Modelo: { $model }. O índice do caderno foi feito neste computador; não foi enviado.
quillui-chat-prov-embedded = O motor do Folio
quillui-chat-prov-fake = O provedor de teste
quillui-chat-prov-unknown = Um provedor desconhecido
quillui-chat-egress-local = Tudo ficou neste computador
quillui-chat-egress-left = Saiu do computador: { $who }
quillui-chat-err-use-global = Usar a região Global
quillui-chat-err-change-key = Trocar a chave
quillui-chat-err-rejected-key = { $name } recusou a chave
quillui-chat-err-sign-in = Entrar
quillui-chat-err-copilot-signed-out = GitHub Copilot não está com a sessão iniciada
quillui-chat-err-copilot-signed-out-body = Entre com sua conta do GitHub e pergunte de novo.
quillui-chat-err-check-copilot = Verificar Copilot
quillui-chat-err-copilot = Não foi possível usar o GitHub Copilot
quillui-chat-err-key-body = A chave está faltando, é inválida ou não tem mais permissão. Troque-a e tente de novo.
quillui-chat-err-another-model = Outro modelo
quillui-chat-err-no-response = { $name } não responde
quillui-chat-err-no-response-body = Está aberto? Quill procura em { $host }.
quillui-chat-err-offline = Sem conexão
quillui-chat-err-offline-body = Não foi possível acessar { $name }. Verifique a conexão com a internet. Com um modelo deste computador, Quill funciona sem ela.
quillui-chat-err-choose-other = Escolher outro modelo
quillui-chat-err-model-missing = Falta o modelo
quillui-chat-err-model-missing-body = { $name } não tem esse modelo.
quillui-chat-err-model-missing-named = { $name } não tem o modelo “{ $model }”.
quillui-chat-err-choose-model = Escolher um modelo
quillui-chat-err-quill-settings = Configurações de Quill
quillui-chat-err-engine = O motor do Folio falhou
quillui-chat-err-engine-body = Não foi possível carregar ou executar o modelo neste computador.
quillui-chat-err-wait = { $name } pede para esperar
quillui-chat-err-wait-body = Você atingiu o limite de pedidos ou de gasto da sua conta. Tente daqui a pouco.
quillui-chat-err-compact = Compactar agora
quillui-chat-err-new-chat = Nova conversa
quillui-chat-err-too-big = Não cabe no modelo
quillui-chat-err-cancelled = Cancelado
quillui-chat-err-ask-again = Perguntar de novo
quillui-chat-err-unfinished = A resposta não terminou
quillui-chat-err-returned = { $name } devolveu um erro
quillui-chat-err-returned-body = Não foi possível responder a esta pergunta.
quillui-chat-send-busy = Quill está terminando de responder em outra conversa
quillui-chat-stop = Parar
quillui-chat-send-tip = Perguntar (Enter). Shift+Enter: nova linha
quillui-chat-open-label = Aberta
quillui-chat-open-remove-tip = Remover a página aberta: perguntar sem ela
quillui-chat-notebook = Caderno
quillui-chat-page-remove-tip = Remover esta página da conversa
quillui-chat-dict-stop-tip = Parar e escrever o ditado (Esc)
quillui-chat-dict-transcribing = Transcrevendo no seu computador…
quillui-chat-dict-tip = Ditar: é transcrito no seu computador e não é enviado sozinho
quillui-chat-attach-tip = Anexar uma imagem ou uma página
quillui-chat-mention-tip = Adicionar uma página (@)
quillui-chat-temporary = Temporária
quillui-chat-foot-pages = { $count ->
        [one] 1 página
       *[other] { $count } páginas
    }
quillui-chat-foot-images = { $count ->
        [one] 1 imagem
       *[other] { $count } imagens
    }
quillui-chat-foot-rest = { $parts } · e o resto do caderno
quillui-chat-foot-recording = Gravando uma reunião: o índice aguarda
quillui-chat-download = Baixar
quillui-chat-preparing-img = Preparando…
quillui-chat-view-larger = Ver maior
quillui-chat-remove-image = Remover a imagem
quillui-chat-open-page = Abrir a página
quillui-chat-ghost-tip = Adicionar a página aberta como contexto
quillui-chat-ghost-label = Página aberta · clique para adicionar
quillui-chat-dict-listening = { $clock } · Ouvindo… é transcrito no seu computador
quillui-chat-vision-yes = Você também pode colar ou arrastar
quillui-chat-vision-downloading = Baixando a parte de visão ({ $mb } MB)…
quillui-chat-vision-download = Baixar antes a parte de visão ({ $mb } MB)
quillui-chat-menu-image = Imagem…
quillui-chat-menu-page = Página…
quillui-chat-menu-page-sub = Buscar no caderno
quillui-chat-menu-open-page = Página aberta
quillui-chat-pages-head = PÁGINAS
quillui-chat-pages-searching = Buscando páginas…
quillui-chat-pages-none = Nenhuma página tem esse nome
quillui-chat-pick-open-path = { $path } · aberta
quillui-chat-key-enter = Enter
quillui-chat-viewer-hint = { $label } · { $w }×{ $h } · clique ou Esc para fechar

# Plan (quill/plan_view.rs)
quillui-chat-plan = Plano
quillui-chat-plan-tip = Quill propõe os passos antes de mexer em qualquer coisa
quillui-chat-plan-done = Plano concluído
quillui-chat-plan-dropped = Plano descartado
quillui-chat-plan-halted = Plano pela metade
quillui-chat-plan-steps = { $count ->
    [one] 1 passo
   *[other] { $count } passos
}
quillui-chat-plan-at = { $at } de { $count }
quillui-chat-plan-change = Peça uma mudança…
quillui-chat-plan-go = Executar
quillui-chat-plan-resume = Continuar
quillui-chat-plan-back = Recuperar
quillui-chat-plan-go-question = Faça o plano
quillui-chat-plan-small = Este modelo não pode alterar o caderno. Escolha outro para executar o plano.
quillui-chat-plan-drop = Descartar

# Flujos (quill/flows_view.rs)
quillui-chat-flows = Fluxos
quillui-chat-flows-none = Pedidos salvos que são executados com um clique.
quillui-chat-flow-new = Novo
quillui-chat-flow-name = Nome
quillui-chat-flow-prompt = O que deve fazer. Escreva entre chaves, {"{{"}assim{"}}"}, o que muda a cada vez.
quillui-chat-flow-plan = Mostrar o plano antes
quillui-chat-flow-deleted = “{ $name }” excluído
quillui-chat-flow-add = Adicionar
quillui-chat-flow-edit = Editar
quillui-chat-flow-go = Executar
quillui-chat-flow-start = Começar
quillui-chat-flow-from = Salvar como fluxo
quillui-chat-flow-word-person = pessoa
quillui-chat-flow-word-language = idioma
quillui-chat-flow-week = Resumo da semana
quillui-chat-flow-week-prompt = Revise minhas tarefas e páginas dos últimos sete dias e crie uma página com o que foi feito e o que falta.
quillui-chat-flow-minutes = Ata para
quillui-chat-flow-minutes-prompt = Escreva a ata da reunião aberta para { $person }: decisões, tarefas e datas.
quillui-chat-flow-translate = Traduzir a página
quillui-chat-flow-translate-prompt = Traduza a página aberta para { $language } em uma nova página, com a mesma formatação.
quillui-chat-thinking = Pensando…
quillui-chat-thought = Pensamento
quillui-chat-plan-tools-off = As ferramentas do Quill estão desativadas. Ative-as em Configurações › Quill para executar o plano.
