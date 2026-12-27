# Tareas de otros servicios y avisos a un canal (crates/connect)
connect-err-address = Esse endereço não vale.
connect-err-key = A chave não vale ou não tem permissão.
connect-err-gone = Não existe, ou esta chave não pode vê-lo.
connect-err-busy = Pedidos demais. O Folio tenta de novo mais tarde.
connect-err-no-way = Ali não é possível passar para esse status a partir do atual.
connect-err-refused = Não foi aceito (erro { $status }).
connect-err-refused-why = Não foi aceito: { $why }
connect-err-network = Sem resposta. Verifique a conexão e o endereço.
connect-err-odd = Respondeu algo que o Folio não entende.
connect-state-open = Aberta
connect-state-closed = Fechada

connect-err-here = Não foi possível salvar no caderno.
connect-no-key = Falta a chave de { $name } neste computador. Coloque em Integrações.
connect-synced =
    { $came ->
        [0] Em dia
        [one] Chegou 1 tarefa
       *[other] Chegaram { $came } tarefas
    }{ $changed ->
        [0] { "" }
        [one] { " " }· 1 alteração
       *[other] { " " }· { $changed } alterações
    }
connect-retry = Tentar de novo
connect-done = Pronto
connect-remove = Remover

# Avisos: lo que llega al canal
connect-say-hello = O Folio vai avisar aqui sobre o que você escolher.
connect-say-test = Teste do Folio.
connect-say-due = Vence: { $title } ({ $page })
connect-say-new = Nova tarefa: { $title } ({ $page })
connect-say-done = Concluída: { $title } ({ $page })
connect-say-due-many = Vencem { $n } tarefas.
connect-say-new-many = { $n } tarefas novas.
connect-say-done-many = { $n } tarefas concluídas.
connect-say-copy-failed = Um backup falhou.
connect-say-sync-failed = A sincronização parou.

# Tablero
connect-menu = Trazer tarefas de…
connect-menu-linked = Tarefas de { $name }…
connect-pill-bad = com problemas
connect-pill-tip = Sincronizar com { $name }
connect-ago-now = agora
connect-ago-min = há { $n } min
connect-ago-hours = há { $n } h
connect-card-pull = { $key } · pull request
connect-clash = Em conflito
connect-clash-here = Aqui: { $text }
connect-clash-there = Em { $name }: { $text }
connect-clash-keep-here = Aqui
connect-clash-text = este texto
connect-clash-other-text = outro texto

# Panel «Traer tareas de…»
connect-panel-title = Trazer tarefas de { $name }
connect-panel-title-none = Trazer tarefas
connect-panel-not-yours = Outra pessoa sincroniza.
connect-panel-connect-first = Antes, conecte Jira, GitHub, GitLab, Trello ou YouTrack.
connect-panel-connect = Conectar
connect-panel-conn = Conta
connect-panel-repo = Repositório
connect-panel-project = Projeto
connect-panel-board = Quadro
connect-panel-choose = Escolher
connect-panel-search = Buscar
connect-panel-asking = Perguntando…
connect-panel-no-places = Esta chave não vê nenhum.
connect-panel-none-found = Sem resultados
connect-panel-pulls = Trazer também pull requests
connect-panel-merges = Trazer também merge requests
connect-panel-columns = Cada coluna, em { $name }
connect-panel-nothing = Nada
connect-panel-create = Criar lá os cartões novos
connect-panel-off = Parar de sincronizar
connect-panel-bring = Trazer tarefas
connect-panel-bring-n =
    { $n ->
        [one] Trazer 1 tarefa
       *[other] Trazer { $n } tarefas
    }
connect-state-label = Etiqueta “{ $name }”

# Ajustes › Integraciones
connect-tasks = Tarefas
connect-notices = Avisos
connect-card-jira = Itens dos seus projetos, na nuvem ou no seu servidor.
connect-card-github = Issues e pull requests dos seus repositórios.
connect-card-gitlab = Issues e merge requests, também no seu servidor.
connect-card-trello = Listas e cartões, com suas subtarefas.
connect-card-youtrack = Itens dos seus projetos.
connect-card-channel = Avisos em um canal.
connect-card-teams = Avisos em um canal, com Workflows.
connect-field-address-of = Endereço: { $example }
connect-field-address-own = Endereço, se não for { $home }
connect-field-email = E-mail (vazio se for seu servidor)
connect-field-key = Chave
connect-field-token = Token
connect-field-webhook = Endereço do webhook
connect-field-missing = Falta a chave.
connect-where-key = Criar a chave
connect-where-webhook = Como criar
connect-key-missing = Falta a chave neste computador
connect-put-key = Colocar a chave
connect-quit = Remover { $name }?
connect-quit-tasks-stay = As tarefas ficam e deixam de ser sincronizadas.

# Página de un canal
connect-chan-channel = Canal
connect-chan-elsewhere = Outro computador avisa
connect-chan-from-here = Avisar deste
connect-chan-test = Enviar um teste
connect-chan-sent = Enviado
connect-chan-what = O que avisar
connect-chan-where = De onde
connect-event-due = Uma tarefa vence
connect-event-new = Nova tarefa
connect-event-done = Tarefa concluída
connect-event-comment = Novo comentário
connect-event-trouble = Um backup ou a sincronização falha
connect-scope = Páginas
connect-scope-all = O caderno inteiro
connect-scope-page = { $name } e suas subpáginas
connect-scope-gone = Uma página que não existe mais

# Apps de este equipo que envían páginas
connect-apps = Apps deste computador
connect-apps-allow = Permitir que outros apps enviem páginas
connect-apps-ask = O Folio pergunta na primeira vez que um tentar.
connect-apps-revoke = Revogar permissão
connect-apps-sent =
    { $n ->
        [0] Sem páginas neste caderno
        [one] Criou 1 página
       *[other] Criou { $n } páginas
    }
connect-app-notify = “{ $name }” quer enviar páginas ao Folio.
connect-app-send = Permitir que “{ $name }” envie páginas?
connect-app-send-note = Poderá criar páginas no caderno aberto e alterar as que criar.
connect-app-change = Permitir que “{ $name }” altere “{ $page }”?
connect-app-change-note = Antes, uma versão é salva no histórico.
connect-add-channel = Adicionar outro canal
connect-say-comment = { $n ->
    [one] Novo comentário em “{ $page }”
   *[other] { $n } novos comentários em “{ $page }”
}
