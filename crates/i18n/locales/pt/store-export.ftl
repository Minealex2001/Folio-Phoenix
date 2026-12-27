# Exportar (crates/interop): textos fijos de las exportaciones y avisos.

store-export-note-canvas-shapes = Telas em .canvas: as formas e os blocos do Folio vão como cartões de texto (a página mantém a tela inteira)
store-export-note-canvas-strokes = Telas em .canvas: os traços à mão não cabem no JSON Canvas (a página mantém a tela inteira)
store-export-note-missing-attachments = Anexos que faltam no caderno (o endereço é mantido)
store-export-note-big-images = Imagens com mais de 40 MiB não incorporadas
store-export-note-unreadable-attachments = Anexos que não puderam ser lidos
store-export-err-page-missing = a página não existe ou está na lixeira
store-export-stage-pages = Exportando páginas
store-export-stage-attachments = Copiando anexos
store-export-kind-task-md = Tarefas: data, prioridade e estado em texto e em um comentário folio
store-export-kind-kanban-md = Quadros Kanban: configuração em um comentário folio (os cartões são as tarefas)
store-export-kind-meeting-md = Reuniões: transcrição legível + dados completos em um comentário folio
store-export-kind-database-md = Bancos de dados: tabela legível da visualização ativa + dados completos em um comentário folio
store-export-kind-database-other = Bancos de dados: tabela da visualização ativa (sem filtros; fórmulas e rollups calculados)
store-export-kind-canvas-md = Telas: um arquivo .canvas junto à página (JSON Canvas, abre no Obsidian) e dados completos em um comentário folio
store-export-kind-toggle-md = Blocos recolhíveis escritos como listas
store-export-kind-callout-md = Destaques escritos como “> [!NOTE]”
store-export-kind-kanban-other = Quadros Kanban mostrados como nota (os cartões aparecem como tarefas)
store-export-kind-meeting-other = Reuniões: resumo e transcrição em texto (sem áudio)
store-export-kind-media-pdf = Áudio e vídeo: só o nome do arquivo (copiado em anexos/)
store-export-kind-files-text = Imagens e arquivos: só o nome
store-export-kind-toc-omitted = Sumários e caminhos de página omitidos
store-export-task-due = vence { $date }
store-export-task-priority = prioridade { $level ->
        [low] baixa
        [medium] média
        [high] alta
        [urgent] urgente
       *[other] { $other }
    }
store-export-task-in-progress = em andamento
store-export-task-untitled = Tarefa sem título
store-export-image-link = Imagem: { $address }
store-export-image-missing = Imagem indisponível: { $address }
store-export-drive-empty = Arquivos do Drive: vazio
store-export-drive-title = Arquivos do Drive
store-export-template-button = botão de modelo
store-export-kanban-note = Quadro Kanban: os cartões são as tarefas desta página.
store-export-meeting = Reunião
store-export-meeting-titled = Reunião: { $title }
store-export-database = Banco de dados
store-export-kanban-md = Quadro Kanban: os cartões são as tarefas desta página.
store-export-toc = Sumário da página
store-export-breadcrumb = Caminho da página
store-export-block = Bloco “{ $kind }”
store-export-embed-missing = Página incorporada que não existe: { $name }
store-export-embed-outside = Página incorporada que não está nesta exportação
store-export-column = Coluna { $index } de { $total }
store-export-pdf-font = não foi possível ler uma fonte
store-export-pdf-failed = não foi possível gerar o PDF
store-export-file = Arquivo: { $name }
store-export-empty = Vazio
store-export-drive-unreadable = (dados do bloco ilegíveis)
store-export-canvas-summary = Tela: { $summary }
store-export-canvas-unreadable = Tela (não é possível ler)
store-export-template-label = Modelo
store-export-template-text = Texto do modelo…
store-export-no-name = Sem nome

# Follow-up pass
store-export-err-create = não foi possível criar { $path }
store-export-notebook-name = Caderno
store-export-err-canvas-svg = SVG da tela
store-export-note-pdf-glyphs = PDF: caracteres sem glifo nas fontes (emoji, CJK) omitidos
