shell-home-tasks = { $count ->
        [one] { $count } tarefa
       *[other] { $count } tarefas
    }
shell-home-events = { $count ->
        [one] { $count } evento
       *[other] { $count } eventos
    }
shell-home-more-tasks = { $count ->
        [one] mais de { $count } tarefa
       *[other] mais de { $count } tarefas
    }
shell-home-more-events = { $count ->
        [one] mais de { $count } evento
       *[other] mais de { $count } eventos
    }
shell-home-all-done = Todas as tarefas de hoje, concluídas.
shell-home-nothing-left = Não falta nada para hoje.
shell-home-nothing-today = Você não tem nada para hoje.
shell-home-lead-fresh = Hoje você tem
shell-home-lead-one-left = Hoje ainda falta
shell-home-lead-more-left = Hoje ainda faltam
shell-home-and = e
shell-home-all-done-one-left = Todas as tarefas de hoje, concluídas. Ainda falta
shell-home-all-done-more-left = Todas as tarefas de hoje, concluídas. Ainda faltam
shell-home-image-open-failed = Não foi possível abrir sua imagem do Início; a paisagem voltou.
shell-home-image-use = Usar no Início
shell-home-image-no-folder = O Folio não tem onde salvar a imagem.
shell-home-image-cannot-open = O Folio não consegue abrir essa imagem. Tente outra: PNG, JPG, WebP, GIF ou BMP, de até 64 MB.
shell-home-frame-hint = Arraste a imagem para cima ou para baixo
shell-home-customise = Personalizar
shell-home-image-stored = O Folio guarda uma cópia neste computador, sem criptografia e fora dos seus cadernos.
shell-home-image-copying = Copiando a imagem…
shell-home-image-change = Alterar…
shell-home-image-own = Usar uma imagem sua…
shell-home-frame = Enquadrar
shell-home-back-to-landscape = Voltar à paisagem
shell-home-your-image = Sua imagem
shell-home-nothing-to-frame = É tão larga que a altura toda já aparece: não há o que enquadrar.
shell-home-scene = Cena
shell-home-color = Cor
shell-home-motion-still = Parada: “Reduzir movimento” está ativado nas Configurações.
shell-home-motion-image = A imagem segue um pouco o mouse.
shell-home-motion-landscape = A paisagem se move devagar e segue um pouco o mouse.
shell-home-motion = Movimento
shell-home-new-event-placeholder = Novo evento… tente “jantar amanhã 21:00”
shell-home-new-task-placeholder = Nova tarefa… tente “amanhã”, p1, #etiqueta
shell-home-task-note = Tarefa
shell-home-all-day = Dia inteiro
shell-home-until = Até às { $time }
shell-home-join = Entrar
shell-home-join-to = Entrar em { $name }
shell-home-prio-highest = Prioridade muito alta
shell-home-prio-high = Prioridade alta
shell-home-prio-medium = Prioridade média
shell-home-prio-low = Prioridade baixa
shell-home-prio-lowest = Prioridade muito baixa
shell-home-task-hint = Enter a adiciona em “{ $inbox }” · Esc fecha · { $shortcut } abre Tarefas
shell-home-event-hint = Enter o cria no seu primeiro calendário (com horário, ou de dia inteiro) · Esc fecha
shell-home-add-task = Adicionar tarefa
shell-home-open-calendar = Abrir o calendário
shell-home-loading = Carregando seu dia…
shell-home-create-event = Criar um evento
shell-home-nothing-today-block = Não há tarefas nem eventos para hoje.
shell-home-open-tasks = Tarefas pendentes
shell-home-view-open-tasks = { $count ->
        [one] Ver a tarefa pendente
       *[other] Ver as { $count } tarefas pendentes
    }
shell-home-next-days = Próximos dias
shell-home-notes-of = Notas de { $date }
shell-home-keep-writing = Continuar escrevendo
shell-home-view-recent = Ver recentes
shell-home-no-notes-that-day = Nenhuma nota foi editada nesse dia.
shell-home-no-notes-yet = Você ainda não editou nenhuma nota.
shell-home-legend-events = Eventos
shell-home-legend-notes = Notas editadas
shell-home-capture-note = Nota
shell-home-capture-event = Evento
shell-home-quick-capture = Captura rápida
shell-home-empty-title = Seu caderno está vazio
shell-home-empty-detail = Crie sua primeira nota ou adicione uma tarefa com a captura rápida.
shell-home-create-note = Criar uma nota
shell-home-part-calendar = Calendário
shell-home-part-favorites = Favoritas
shell-home-part-roots = Páginas principais
shell-home-part-search = Buscar
shell-home-part-clock = Relógio
shell-home-part-notebook = Status do caderno
shell-home-part-news = Novidades da versão
shell-home-part-tip = Dica do dia
shell-home-part-up = Subir
shell-home-part-remove = Remover
shell-home-arrange = Personalizar o Início
shell-home-arrange-reset = Como era
shell-home-arrange-add = Adicionar
shell-home-arrange-all = Já estão todos.
shell-home-favorites-none = Adicione-as pelo menu de cada página.
shell-home-search-notebook = Buscar no caderno
shell-home-notebook-pages = { $count ->
    [one] { $count } página
   *[other] { $count } páginas
}
shell-home-notebook-tasks = { $count ->
    [one] { $count } tarefa aberta
   *[other] { $count } tarefas abertas
}
shell-home-notebook-locked = Com senha
shell-home-notebook-plain = Sem senha
shell-home-notebook-cloud = No Folio Cloud
shell-home-notebook-backup = Último backup: { $when }
shell-home-news-title = Novidades do Folio { $version }
shell-home-news-1 = Modelos e blocos sincronizados.
shell-home-news-2 = PDFs, vídeos e áudio aparecem dentro da página.
shell-home-news-3 = Mais cores de destaque, a sua e um tema OLED.
shell-home-news-4 = Um Início do seu jeito.
shell-home-news-all = Todas as novidades
shell-home-tip-1 = Digite “/” em uma linha vazia para ver todos os blocos.
shell-home-tip-2 = Digite “@” para criar um link para outra página.
shell-home-tip-3 = [search] busca de qualquer tela.
shell-home-tip-4 = “Ligar para Ana amanhã às 10” cria a tarefa com data e hora.
shell-home-tip-5 = Arraste uma página da árvore para o texto e ela vira um link.
shell-home-tip-6 = Abra Quill com [quill] e pergunte algo sobre seu caderno.
shell-home-tip-7 = Qualquer página pode ser salva como modelo pelo menu dela.
shell-home-tip-8 = Um bloco sincronizado muda ao mesmo tempo em todas as páginas.
shell-home-tip-9 = O histórico de cada página está no painel direito.
shell-home-tip-10 = Selecione um texto para ver a barra de formatação.
shell-home-tip-11 = [zen] deixa só o texto na tela.
shell-home-tip-12 = Os atalhos são alterados em Configurações › Atalhos.
