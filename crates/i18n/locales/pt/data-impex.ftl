# Importar y exportar: diálogos, progreso y resúmenes.

data-impex-n-pages = { $count ->
        [one] { $count } página
       *[other] { $count } páginas
    }
data-impex-n-blocks = { $count ->
        [one] { $count } bloco
       *[other] { $count } blocos
    }
data-impex-n-attachments = { $count ->
        [one] { $count } anexo
       *[other] { $count } anexos
    }
data-impex-n-databases = { $count ->
        [one] { $count } banco de dados
       *[other] { $count } bancos de dados
    }
data-impex-n-canvases = { $count ->
        [one] { $count } tela (.canvas), cada uma em sua página.
       *[other] { $count } telas (.canvas), cada uma em sua página.
    }
data-impex-n-evernote = { $count ->
        [one] Lido do Evernote: { $count } nota.
       *[other] Lido do Evernote: { $count } notas.
    }
data-impex-n-keep = { $count ->
        [one] Lido do Google Keep: { $count } nota.
       *[other] Lido do Google Keep: { $count } notas.
    }
data-impex-n-trello = { $count ->
        [one] Lido do Trello: { $count } quadro.
       *[other] Lido do Trello: { $count } quadros.
    }
data-impex-n-sections = { $count ->
        [one] { $count } seção nova.
       *[other] { $count } seções novas.
    }
data-impex-n-pages-bare = { $count ->
        [one] { $count } página
       *[other] { $count } páginas
    }
data-impex-spoken-list = { $rest } ou { $last }
data-impex-under-tenth = menos de 0,1 s
data-impex-old-pw-placeholder = Senha do Folio anterior
data-impex-export-here = Exportar aqui
data-impex-export-failed = Não foi possível exportar
data-impex-size-in-time = { $size } em { $time }
data-impex-export-approx = O que foi exportado de forma aproximada:
data-impex-export-cancelled = Exportação cancelada
data-impex-saved-to = Salvo em { $path }
data-impex-export-skipped = O que não foi possível exportar:
data-impex-export-done = Exportação concluída
data-impex-no-half-file = Nenhum arquivo ficou pela metade.
data-impex-what-you-chose = O que você escolheu
data-impex-is-notebook = { $name } é um caderno inteiro (ou o traz dentro). Cadernos são importados como um caderno novo; este não é alterado.
data-impex-only-loose = Aqui só se adicionam páginas avulsas: arquivos Markdown (.md), de texto (.txt), páginas da web (.html) ou tabelas (.csv).
data-impex-default-name = arquivos
data-impex-wrapper-title = Importado · { $name }
data-impex-writer-stopped = o processo de gravação parou
data-impex-no-notebook-made = Nenhum caderno foi criado.
data-impex-is-obsidian = Reconhecido como cofre do Obsidian.
data-impex-import-approx = O que foi importado de forma aproximada:
data-impex-per-teamspace = Em cadernos novos, um por teamspace (“{ $name }”), sem criptografia: você pode criptografá-los em Configurações.
data-impex-new-notebook-plain = No caderno novo “{ $name }”, sem criptografia.
data-impex-import-done = Importação concluída
data-impex-import-cancelled = Importação cancelada
data-impex-no-page-made = Nenhuma página foi criada.
data-impex-import-skipped = O que não foi importado:
data-impex-import-failed = Não foi possível importar
data-impex-search-here = Buscar aqui
data-impex-stage-checking-pw = Verificando a senha
data-impex-stage-prep-encrypt = Preparando a criptografia do caderno novo
data-impex-stage-reading = Descriptografando e lendo o caderno
data-impex-stage-pages = Copiando páginas
data-impex-stage-attachments = Copiando anexos
data-impex-old-wrong-pw = A senha não está correta. É a que você usava para abrir este caderno no Folio anterior.
data-impex-old-kept = O caderno do Folio anterior continua onde estava, sem alterações.
data-impex-old-new-encrypted = No caderno novo “{ $name }”, criptografado com a mesma senha.
data-impex-old-dup-ids = { $count ->
        [one] { $count } bloco com identificador vazio ou repetido recebeu um novo
       *[other] { $count } blocos com identificador vazio ou repetido receberam um novo
    }
data-impex-old-tree-unreadable = não foi possível ler a ordem das páginas: elas seguem a ordem de criação
data-impex-old-pages-failed = { $count ->
        [one] { $count } página danificada chegou vazia
       *[other] { $count } páginas danificadas chegaram vazias
    }
data-impex-old-att-missing = { $count ->
        [one] { $count } anexo citado em blocos não estava na pasta
       *[other] { $count } anexos citados em blocos não estavam na pasta
    }
data-impex-old-att-failed = { $count ->
        [one] { $count } anexo não pôde ser lido
       *[other] { $count } anexos não puderam ser lidos
    }
data-impex-old-done = Caderno importado
data-impex-stage-preparing = Preparando
data-impex-old-brought = Foram trazidos: páginas e subpáginas com sua ordem, blocos, tarefas, a lixeira e os anexos.
data-impex-old-no-folder = A pasta do Folio anterior não foi encontrada neste computador. Se ela está em outro lugar, escolha com “Outra pasta…”.
data-impex-old-none = Não há cadernos do Folio anterior nesta pasta.
data-impex-old-encrypted = Criptografado
data-impex-old-changed = alterado em { $day }/{ $month }/{ $year }
data-impex-old-format = formato antigo
data-impex-searched-in = Buscado em { $path }
data-impex-old-type-pw = Digite a senha com que você abria este caderno no Folio anterior.
data-impex-old-checking = Verificando a senha… (pode levar alguns segundos)
data-impex-old-encrypt-new = Criptografar o caderno novo com esta mesma senha
data-impex-old-not-encrypted = Este caderno não estava criptografado: não é preciso senha. O caderno novo ficará sem criptografia (você pode criptografá-lo depois em Configurações).
data-impex-old-will-bring = Serão trazidos: páginas e subpáginas com sua ordem, blocos, tarefas, a lixeira e os anexos.
data-impex-old-wont-bring = Ainda não são trazidos: comentários, modelos, conversas com Quill, conexões de integrações nem o histórico de versões.
data-impex-old-untouched = O caderno do Folio anterior não é modificado: continua onde está.
data-impex-scope-page = Esta página
data-impex-scope-tree = Esta página e suas subpáginas
data-impex-scope-all = O caderno inteiro
data-impex-what-export = O que exportar
data-impex-format = Formato
data-impex-old-plain = Sem criptografia
data-impex-old-encrypt-new-detail = Recomendado. Se você desmarcar, o caderno novo ficará sem criptografia neste computador.
data-impex-scope-page-detail = “{ $title }”, sem suas subpáginas.
data-impex-scope-tree-detail = Uma pasta que reproduz a árvore de páginas.
data-impex-scope-all-detail = Todas as páginas de “{ $name }”.
data-impex-zip = Compactar em um arquivo ZIP
data-impex-export-pw = Senha do caderno
data-impex-warn-encrypted = Este caderno está criptografado, mas o que for exportado NÃO estará: qualquer pessoa com os arquivos poderá lê-los.
data-impex-warn-plain = O que for exportado não é criptografado: qualquer pessoa com os arquivos poderá lê-los.
data-impex-prev-folio = Folio anterior
data-impex-loose-pages = Páginas avulsas
data-impex-note-pages = Para trazer um caderno inteiro (OneNote, Evernote, Notion, Obsidian, o Folio anterior…), cria-se um caderno novo: use “Importar um caderno”. Nada é sobrescrito. Nada é baixado da internet.
data-impex-cancelling = Cancelando…
data-impex-preparing = Preparando…
data-impex-loose-pages-detail = Arquivos Markdown (.md), de texto (.txt), páginas da web (.html) ou tabelas (.csv). Cada arquivo vira uma página deste caderno.
data-impex-cancel-note-old = Você pode cancelar: nada ficará pela metade. O caderno do Folio anterior não é modificado.
data-impex-cancel-note = Você pode cancelar: nada ficará pela metade.
data-impex-ts-sections-new = Cada teamspace como uma seção do caderno novo
data-impex-ts-own = Cada teamspace em seu próprio caderno
data-impex-section-new = Será criado um caderno novo, “{ $title }”, com as páginas desta seção e tudo o que há nelas: blocos, anexos e propriedades.
data-impex-section-warn-enc = O caderno novo é criado sem criptografia: você pode criptografá-lo depois em Configurações. Se algo falhar ou você cancelar, este caderno continua como estava.
data-impex-section-warn-plain = O caderno novo é criado sem criptografia (você pode criptografá-lo em Configurações). Se algo falhar ou você cancelar, este caderno continua como estava.
data-impex-process-stopped = o processo parou
data-impex-section-kept = Este caderno continua como estava; nenhum caderno foi criado.
data-impex-section-trashed = A seção está na lixeira deste caderno (30 dias).
data-impex-section-trash-failed = O caderno novo está pronto, mas não foi possível mover a seção para a lixeira e ela continua aqui: { $error }
data-impex-section-done = Seção movida para um caderno novo
data-impex-cancelled = Cancelado
data-impex-exporting = Exportando…
data-impex-pick-notebook = Escolha o caderno que você quer trazer.
data-impex-unlock-title = Desbloquear “{ $name }”
data-impex-notion-title = Importar do Notion
data-impex-moving = Movendo para um caderno novo…
data-impex-export-title = Exportar
data-impex-is-nb-title = Isto é um caderno
data-impex-pages-title = Importar páginas
data-impex-import-title-plain = Importar
data-impex-export-btn = Exportar…
data-impex-create-notebook = Criar um caderno novo
data-impex-import-notebook = Importar um caderno…
data-impex-pick-files = Escolher arquivos…
data-impex-pick-folder = Escolher pasta…
data-impex-other-folder = Outra pasta…
data-impex-checking = Verificando…
data-impex-open-notebook = Abrir caderno
data-impex-importing = Importando…
data-impex-old-to-new = Do Folio anterior para um caderno novo.
data-impex-import-title = Importar “{ $name }”
data-impex-notion-sub = { $count ->
        [one] A exportação traz { $count } teamspace. Escolha qual importar e onde.
       *[other] A exportação traz { $count } teamspaces. Escolha quais importar e onde.
    }
data-impex-move = Mover para um caderno novo
data-impex-export-sub = { $formats }, no seu computador.
data-impex-pages-sub = Adicione páginas avulsas a “{ $name }”.
data-impex-ts-sections-detail = O habitual: tudo junto, Quill vê tudo.
data-impex-ts-sections-here = Cada teamspace como uma seção deste caderno
data-impex-ts-own-detail = Separados: senha, bloqueio e memória de Quill próprios. São criados sem criptografia.
data-impex-section-trash = Quando estiver pronto, a seção vai para a lixeira deste caderno, onde pode ser recuperada por 30 dias.
data-impex-section-failed = Não foi possível mover a seção
data-impex-section-default = Seção
data-impex-zip-detail = Um único arquivo, prático para guardar ou enviar.
data-impex-old-readonly = O Folio só lê esses cadernos: eles ficam onde estão, sem alterações. O que você escolher é copiado para um caderno novo.
data-impex-wait = Aguarde o fim da importação ou exportação.
data-impex-from-title = De onde você vem?
data-impex-from-sub = O que você trouxer vai para um caderno novo.
data-impex-from-old = Também os cadernos criptografados
data-impex-from-notion = Conectar ou um ZIP
data-impex-from-notion-web = O ZIP que ele exporta
data-impex-from-onenote = .one, .onepkg ou ZIP
data-impex-from-obsidian = A pasta do cofre
data-impex-from-others = Outros
data-impex-from-files = Arquivos
data-impex-from-files-detail = Markdown, HTML, texto, CSV
data-impex-from-folder = Uma pasta
data-impex-from-folder-detail = Com suas subpastas
data-impex-from-backup = Backup do Folio
data-impex-from-offline = Nada é baixado da internet.
data-impex-notion-zip-title = ZIP do Notion
data-impex-notion-step-1 = No Notion, abra Configurações › Geral › “Exportar todo o conteúdo do espaço de trabalho”.
data-impex-notion-step-3 = O Notion envia um link por e-mail. Baixe o ZIP e escolha-o aqui.
data-impex-onenote-step-1 = No navegador, abra o OneNote para a Web e seus blocos de anotações.
data-impex-onenote-step-2 = Clique com o botão direito em um › “Exportar bloco de anotações”.
data-impex-onenote-step-3 = Escolha o ZIP aqui. .one e .onepkg também servem.
data-impex-onenote-note = O OneNote só oferece isso em contas pessoais do OneDrive.
data-impex-evernote-step-1 = No Evernote para computador, abra a lista de cadernos.
data-impex-evernote-step-2 = Menu “…” de um caderno › “Exportar caderno…” › ENEX.
data-impex-evernote-step-3 = Escolha o arquivo aqui. Você pode escolher vários.
data-impex-from-word = .docx, também do Google Docs
data-impex-from-keep = O download do Google Takeout
data-impex-from-trello = Quadros exportados (.json)
data-impex-word-step-1 = Do Word, o documento como está (.docx). Um .doc antigo, salve antes como .docx.
data-impex-word-step-2 = Do Google Docs: Arquivo › Fazer download › Microsoft Word (.docx).
data-impex-word-step-3 = Escolha os documentos aqui, ou um ZIP com vários.
data-impex-keep-step-1 = Em takeout.google.com, deixe marcado só o Keep e clique em “Próxima etapa”.
data-impex-keep-step-2 = Crie a exportação. O Google avisa por e-mail quando estiver pronta: baixe o ZIP.
data-impex-keep-step-3 = Escolha-o aqui, sem descompactar.
data-impex-trello-step-1 = No Trello, abra o quadro e o menu “…” dele.
data-impex-trello-step-2 = “Imprimir, exportar e compartilhar” › exportar como JSON. Salve o arquivo.
data-impex-trello-step-3 = Escolha-o aqui: vários de uma vez, ou o ZIP de uma área de trabalho inteira.
data-impex-obsidian-step-1 = O cofre é uma pasta do seu computador: a que tem “.obsidian” dentro.
data-impex-obsidian-step-2 = Escolha-a aqui.
data-impex-notion-how = Como vamos trazer?
data-impex-notion-connect = Conectar ao Notion
data-impex-notion-connect-detail = Com os tipos de cada coluna, as visualizações e os comentários. Usa a internet.
data-impex-notion-more = Traz mais
data-impex-notion-zip = Um ZIP exportado
data-impex-notion-zip-detail = Sem internet. Mantém os espaços de equipe.
data-impex-note-new = Será criado um caderno novo com o que for importado, sem criptografia (você pode criptografá-lo depois em Configurações). Nada é baixado da internet.
data-impex-is-notion = Reconhecido como exportação do Notion.
data-impex-notion-step-2 = Formato “HTML”, que traz mais que “Markdown e CSV” (também serve). Se aparecer “Incluir páginas privadas”, ative.
data-impex-notion-reads = O Folio só lê: não muda nada lá.
data-impex-notion-token-1 = Abra a página de permissões do Notion.
data-impex-notion-token-2 = Clique em “New token”, dê um nome e escolha 7 dias.
data-impex-notion-token-3 = “Create token”, copie e cole aqui.
data-impex-notion-open = Abrir o Notion
data-impex-notion-paste = Cole a permissão
data-impex-notion-refused = O Notion não aceita. Copie por inteiro ou crie outra.
data-impex-notion-expired = O Notion não aceita mais a permissão. Crie outra para continuar.
data-impex-notion-offline = Sem conexão com o Notion.
data-impex-notion-disk = Não foi possível salvar no disco: { $error }
data-impex-notion-said = O Notion respondeu com um erro ({ $error }).
data-impex-notion-nothing = Essa permissão não alcança nenhuma página.
data-impex-notion-listing = { $count ->
        [one] { $count } página encontrada…
       *[other] { $count } páginas encontradas…
    }
data-impex-notion-keyring = Fica no chaveiro deste computador e é apagada no final.
data-impex-notion-memory = Este computador não tem chaveiro: a permissão é esquecida ao fechar o Folio.
data-impex-notion-owner = Nos planos gratuito e Business, por padrão só quem é proprietário do espaço pode criá-la.
data-impex-notion-half = Ficou pela metade. Com a permissão, continua de onde parou.
data-impex-notion-discard = Descartar o que veio
data-impex-notion-pick = O que você quer trazer?
data-impex-notion-pick-sub = As páginas de primeiro nível, com tudo o que há dentro.
data-impex-notion-each = Cada uma chega como
data-impex-notion-as-section = Seção
data-impex-notion-as-page = Página
data-impex-notion-new = caderno novo
data-impex-notion-bring = Trazer
data-impex-notion-bringing = Trazendo do Notion
data-impex-notion-meanwhile = Você pode fechar isto e continuar o que estava fazendo.
data-impex-notion-making = Montando o caderno…
data-impex-notion-of = { $done } de { $total } páginas
data-impex-notion-left = { $count ->
        [one] falta cerca de { $count } min
       *[other] faltam uns { $count } min
    }
data-impex-notion-waiting = Sem conexão: continua quando voltar.
data-impex-notion-stopping = Parando…
data-impex-notion-stop = Parar
data-impex-notion-behind = Continuar em segundo plano
data-impex-notion-halted = A importação do Notion ficou pela metade
data-impex-notion-ready = { $count ->
        [one] Notion: { $count } página em um caderno novo
       *[other] Notion: { $count } páginas em um caderno novo
    }
data-impex-notion-see = Ver
data-impex-notion-not-forgotten = Não foi possível apagar a permissão do chaveiro: remova-a no Notion.
data-impex-notion-revoke = Remover no Notion
data-impex-here = Já está aqui
data-impex-here-of = Seu { $app } já está aqui
data-impex-word-pages = { $count ->
        [one] página
       *[other] páginas
    }
data-impex-word-databases = { $count ->
        [one] banco de dados
       *[other] bancos de dados
    }
data-impex-word-files = { $count ->
        [one] arquivo
       *[other] arquivos
    }
data-impex-changed = { $count ->
        [one] Uma coisa mudou um pouco
       *[other] { $count } coisas mudaram um pouco
    }
data-impex-left-out = { $count ->
        [one] Uma coisa ficou de fora
       *[other] { $count } coisas ficaram de fora
    }
data-impex-notion-cut = Ficou pela metade
data-impex-notion-go-on = Continuar
data-impex-notion-halted-kept = O que veio está salvo.
data-impex-notion-forgotten = Permissão apagada deste computador
data-impex-of-pages = de { $total } páginas
data-impex-of = de { $total }
