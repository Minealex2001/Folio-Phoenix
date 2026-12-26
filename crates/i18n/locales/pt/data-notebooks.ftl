# Libretas: papelera, mover, mantenimiento, asociación de archivos.

data-notebooks-assoc-type = Backup do { $app }
data-notebooks-assoc-comment = Notas, tarefas, calendário e reuniões
data-notebooks-maint-snapshot = Não foi possível salvar uma versão
data-notebooks-maint-prune = Não foi possível podar as versões antigas
data-notebooks-maint-trash = Não foi possível esvaziar a lixeira antiga
data-notebooks-maint-gc = Não foi possível liberar os arquivos não usados
data-notebooks-move-search = Buscar uma página ou pasta
data-notebooks-move-root = Raiz do caderno
data-notebooks-move-current = Local atual
data-notebooks-move-none = Nenhuma página nem pasta tem esse nome.
data-notebooks-move-here = Mover para cá
data-notebooks-move-title = Mover “{ $title }”
data-notebooks-move-sub = Escolha onde colocar: irá para o fim dessa página ou pasta.
data-notebooks-trash-never = não expira
data-notebooks-trash-restored-in = “{ $title }” restaurada em “{ $parent }”
data-notebooks-trash-search = Buscar na lixeira
data-notebooks-trash-restore-failed = Não foi possível restaurar: { $error }
data-notebooks-trash-restore-timeout = Não foi possível restaurar: tempo esgotado
data-notebooks-trash-deleted = “{ $title }” foi excluída para sempre
data-notebooks-trash-delete-failed = Não foi possível excluir: { $error }
data-notebooks-trash-delete-timeout = Não foi possível excluir: tempo esgotado
data-notebooks-trash-empty-failed = Não foi possível esvaziar a lixeira: { $error }
data-notebooks-trash-empty-timeout = Não foi possível esvaziar a lixeira: tempo esgotado
data-notebooks-trash-moved = Movida em { $when }
data-notebooks-trash-returns-to = voltará para “{ $parent }”
data-notebooks-trash-restore = Restaurar
data-notebooks-trash-delete-forever = Excluir para sempre
data-notebooks-trash-title = Lixeira
data-notebooks-trash-detail = As páginas são excluídas sozinhas após { $days } dias. Enquanto isso, você pode restaurá-las com as subpáginas.
data-notebooks-trash-empty = Esvaziar lixeira
data-notebooks-trash-read-failed = Não foi possível ler a lixeira: { $error }
data-notebooks-trash-is-empty = A lixeira está vazia
data-notebooks-trash-no-match = Nenhuma página corresponde à busca
data-notebooks-trash-confirm-title = Excluir para sempre?
data-notebooks-trash-confirm-empty-title = Esvaziar a lixeira?
data-notebooks-trash-today = será excluída hoje
data-notebooks-trash-tomorrow = será excluída amanhã
data-notebooks-trash-restored-root-gone = “{ $title }” restaurada no nível raiz (a página superior não existe mais)
data-notebooks-trash-restored-root = “{ $title }” restaurada no nível raiz
data-notebooks-trash-returns-root = voltará para o nível raiz
data-notebooks-trash-root = nível raiz
data-notebooks-trash-confirm-one = “{ $title }” e suas subpáginas serão excluídas definitivamente, com todas as versões. Não dá para desfazer.
data-notebooks-trash-in-days = { $count ->
        [one] será excluída em { $count } dia
       *[other] será excluída em { $count } dias
    }
data-notebooks-trash-subpages = { $count ->
        [one] { $count } subpágina
       *[other] { $count } subpáginas
    }
data-notebooks-trash-emptied = { $count ->
        [one] Lixeira esvaziada ({ $count } página excluída)
       *[other] Lixeira esvaziada ({ $count } páginas excluídas)
    }
data-notebooks-trash-confirm-empty = { $count ->
        [one] { $count } página da lixeira será excluída definitivamente, com suas versões. Não dá para desfazer.
       *[other] { $count } páginas da lixeira serão excluídas definitivamente, com suas versões. Não dá para desfazer.
    }

data-notebooks-synced-name = Caderno sincronizado
