# Quill: lo que dicen las tarjetas de permiso (una línea por cambio).
quillcore-actions-add-blocks = { $count ->
    [one] Adicionar 1 bloco a { $page }
   *[other] Adicionar { $count } blocos a { $page }
}
quillcore-actions-edit-block = Alterar um bloco de { $page }
quillcore-actions-remove-blocks = { $count ->
    [one] Remover 1 bloco de { $page }
   *[other] Remover { $count } blocos de { $page }
}
quillcore-actions-create-page = Criar a página { $page }
quillcore-actions-root = a raiz
quillcore-actions-set-icon = Colocar o ícone { $icon } em { $page }
quillcore-actions-remove-icon = Remover o ícone de { $page }
quillcore-actions-create-task = Criar a tarefa { $title } em { $page }
quillcore-actions-update-task = Atualizar uma tarefa de { $page }
quillcore-actions-trash-with-subpages = { $count ->
    [one] Mover { $page } e 1 subpágina para a lixeira
   *[other] Mover { $page } e { $count } subpáginas para a lixeira
}
quillcore-actions-trash = Mover { $page } para a lixeira
quillcore-actions-delete-with-subpages = { $count ->
    [one] Excluir para sempre { $page } e 1 subpágina
   *[other] Excluir para sempre { $page } e { $count } subpáginas
}
quillcore-actions-empty-trash = { $count ->
    [one] Esvaziar a lixeira (1 página)
   *[other] Esvaziar a lixeira ({ $count } páginas)
}
quillcore-actions-setting-theme = Tema
quillcore-actions-setting-accent = Destaque
quillcore-actions-setting-font = Fonte dos títulos
quillcore-actions-appearance = Alterar a aparência: { $changes }

quillcore-actions-dest-start = No início
quillcore-actions-dest-end = No fim
quillcore-actions-dest-after = Depois de { $block }
quillcore-actions-move-start = para o início de { $page }
quillcore-actions-move-end = para o fim de { $page }
quillcore-actions-move-after = para depois de { $block } em { $page }
quillcore-actions-move-blocks = { $count ->
    [one] Mover 1 bloco { $place }
   *[other] Mover { $count } blocos { $place }
}
quillcore-actions-convert-block = Converter um bloco de { $page } em { $kind }
quillcore-actions-restore-with-subpages = { $count ->
    [one] Tirar { $page } e 1 subpágina da lixeira
   *[other] Tirar { $page } e { $count } subpáginas da lixeira
}
quillcore-actions-restore = Tirar { $page } da lixeira
quillcore-actions-trash-name = Lixeira
quillcore-actions-change-fields = Alterar { $what } de { $page }
quillcore-actions-restore-version = Voltar { $page } à versão de { $when }
quillcore-actions-untitled-event = (sem título)
quillcore-actions-ev-days = De { $from } a { $to } (o dia todo)
quillcore-actions-ev-all-day = { $day } (o dia todo)
quillcore-actions-ev-same-day = { $day }, das { $from } às { $to }
quillcore-actions-ev-span = De { $from_day } às { $from } até { $to_day } às { $to }
quillcore-actions-ev-at = { $day }, às { $time }
quillcore-actions-ev-repeats = Repete-se
quillcore-actions-ev-where = Onde: { $value }
quillcore-actions-ev-calendar = Calendário: { $value }
quillcore-actions-ev-absent = Não existe
quillcore-actions-ev-deleted = Excluído
quillcore-actions-create-event = Criar o evento { $title } em { $calendar }
quillcore-actions-edit-event = Alterar o evento { $title }{ $scope }
quillcore-actions-delete-event = Excluir o evento { $title }{ $scope }
quillcore-actions-scope-one = {" "}(só dessa vez)
quillcore-actions-scope-following = {" "}(essa vez e as próximas)
quillcore-actions-field-width = Largura total
quillcore-actions-field-tags = Etiquetas
quillcore-actions-field-description = Descrição
quillcore-actions-kind-paragraph = Parágrafo
quillcore-actions-kind-h1 = Título 1
quillcore-actions-kind-h2 = Título 2
quillcore-actions-kind-h3 = Título 3
quillcore-actions-kind-bullet = Lista
quillcore-actions-kind-numbered = Lista numerada
quillcore-actions-kind-todo = Caixa de seleção
quillcore-actions-kind-quote = Citação
quillcore-actions-kind-callout = Destaque
quillcore-actions-kind-toggle = Alternância
quillcore-actions-kind-code = Código
quillcore-actions-kind-block = Bloco
quillcore-actions-duplicate-page = Duplicar a página { $page }
quillcore-actions-create-folder = Criar a pasta { $page }
