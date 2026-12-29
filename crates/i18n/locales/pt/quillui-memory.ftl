# Quill: interfaz.

quillui-memory-f-all = Tudo
quillui-memory-f-chat = Chats
quillui-memory-f-page = Notas
quillui-memory-f-meeting = Reuniões
quillui-memory-f-import = Importadas
quillui-memory-f-manual = Manuais
quillui-memory-f-pinned = Fixadas
quillui-memory-o-chat = De um chat
quillui-memory-o-page-named = De “{ $label }”
quillui-memory-o-page = De uma nota
quillui-memory-o-meeting = De uma reunião
quillui-memory-o-import-named = Importado de { $label }
quillui-memory-o-import = Importado de outra IA
quillui-memory-o-manual = Adicionado à mão
quillui-memory-fake-provider = o provedor de teste
quillui-memory-learnt-extracted = Extraído com { $name }
quillui-memory-learnt = Aprendido com { $name }
quillui-memory-day-today = hoje
quillui-memory-day-yesterday = ontem
quillui-memory-g-pinned = Fixadas
quillui-memory-g-recent = Recentes
quillui-memory-g-older = Anteriores
quillui-memory-err-no-notebook = não há nenhum caderno aberto
quillui-memory-err-timeout = o caderno não respondeu a tempo
quillui-memory-fail-edit = Não foi possível corrigir a lembrança.
quillui-memory-fail-pin = Não foi possível fixar a lembrança.
quillui-memory-fail-delete = Não foi possível apagar a lembrança.
quillui-memory-fail-restore = Não foi possível recuperar a lembrança.
quillui-memory-fail-add = Não foi possível adicionar a lembrança.
quillui-memory-fail-other = Não foi possível fazer a alteração.
quillui-memory-learnt-bar = { $count ->
        [one] Quill aprendeu 1 coisa nova { $from }. Está marcada como nova.
       *[other] Quill aprendeu { $count } coisas novas { $from }. Estão marcadas como novas.
    }
quillui-memory-from-chat = de um chat
quillui-memory-from-page-named = de “{ $label }”
quillui-memory-from-page = de uma nota
quillui-memory-from-meeting = de uma reunião
quillui-memory-toast-edited = Lembrança corrigida. Quill já usa a versão nova.
quillui-memory-toast-pinned = Fixada: Quill vai tê-la sempre presente.
quillui-memory-toast-unpinned = Não está mais fixada.
quillui-memory-toast-added = Lembrança adicionada. Quill já a leva em conta.
quillui-memory-toast-no-chat = Essa conversa não existe mais.
quillui-memory-toast-no-meeting = Essa reunião não está mais no caderno.
quillui-memory-toast-learning-on = Quill aprende com { $what }.
quillui-memory-toast-learning-off = Quill deixa de aprender com { $what }. O que já sabe permanece.
quillui-memory-what-chats = os chats
quillui-memory-what-pages = as notas
quillui-memory-what-meetings = as reuniões
quillui-memory-crumb = Memória
quillui-memory-title = Memória de Quill
quillui-memory-intro = O que Quill sabe sobre você e sobre “{ $name }”. Ele aprende sozinho com seus chats, notas e reuniões. Aqui você vê, corrige ou apaga; se uma lembrança estiver errada, Quill deixa de usá-la assim que você a mudar.
quillui-memory-empty-filter = Não há lembranças em “{ $filter }”.
quillui-memory-empty-search = Nada na memória corresponde a “{ $query }”.
quillui-memory-empty-search-filter = Nada na memória corresponde a “{ $query }” com este filtro.
quillui-memory-count = { $count ->
        [0] Memória vazia
        [one] 1 lembrança
       *[other] { $count } lembranças
    }
quillui-memory-learning = Quill está aprendendo…
quillui-memory-paused-busy = O aprendizado está pausado: o computador está ocupado com outro programa.
quillui-memory-results = { $count ->
        [one] 1 resultado
       *[other] { $count } resultados
    }
quillui-memory-add-title = Adicionar uma lembrança
quillui-memory-add-hint = Enter salva · Esc cancela. Um fato por lembrança, que seja entendido sozinho.
quillui-memory-edit-hint = Enter salva · Esc cancela
quillui-memory-open-chat = Abrir o chat “{ $label }”
quillui-memory-open-meeting = Abrir a reunião “{ $label }”
quillui-memory-open-origin = Abrir a origem
quillui-memory-edited-by-you = corrigida por você
quillui-memory-new = Nova
quillui-memory-unpin = Desafixar
quillui-memory-pin = Fixar: Quill a tem sempre presente
quillui-memory-correct = Corrigir
quillui-memory-ph-search = Buscar na memória…
quillui-memory-ph-add = Algo que Quill deva saber sobre você…
quillui-memory-ph-edit = A lembrança corrigida
quillui-memory-close-notice = Fechar o aviso
quillui-memory-show-more = Mostrar mais ({ $rest })
quillui-memory-clear-search = Limpar a busca
quillui-memory-add-btn-tip = Adicionar uma lembrança à mão
quillui-memory-empty-chat = Conversar com Quill
quillui-memory-empty-add = Adicionar uma à mão
quillui-memory-empty-import = Importar de outra IA
quillui-memory-empty-title = Quill ainda não lembra nada deste caderno
quillui-memory-empty-desc = Vai aprender sozinho com seus chats, notas e reuniões: quem cuida do quê, o que foi decidido, como você gosta de trabalhar. Tudo aparece aqui com sua origem, para você corrigir ou apagar.
quillui-memory-card-learns = Aprende com
quillui-memory-card-learns-desc = Desligue uma fonte e Quill deixa de aprender com ela. O que já sabe permanece até você apagar.
quillui-memory-learns-off = Quill está desligado ou sem modelo: não aprende nada até você configurá-lo.
quillui-memory-learns-no-model = Não aprende: falta um modelo. Pode ser deste computador ou da nuvem.
quillui-memory-learns-needs-far = Aprende com um modelo da nuvem ou com a sua chave.
quillui-memory-learn-with = Aprender com { $name }
quillui-memory-learn-trouble = Não consegue aprender agora: { $error } Vai tentar de novo mais tarde.
quillui-memory-card-import = Importar de outra IA
quillui-memory-card-import-desc = Traz o que ChatGPT, Claude ou Gemini lembram de você. Você vê a lista antes de salvar qualquer coisa.
quillui-memory-card-stored = Onde é salva
quillui-memory-card-stored-desc = Dentro de “{ $name }”, criptografada com ele. Outro caderno tem sua própria memória e Quill não mistura as duas. Vai junto nos backups.
quillui-memory-card-uses = Como é usada
quillui-memory-card-uses-desc = Quill busca na memória como nas suas páginas e a cita quando a usa. As lembranças fixadas ele tem sempre presentes. Em um chat temporário, não a usa nem a amplia.
quillui-memory-settings-btn = Configurações da memória
quillui-memory-src-off-cloud = desligado: iria para { $provider }
quillui-memory-warn = Para aprender com { $what }, Quill vai enviar o texto a { $provider }. Ele sai do computador e é tratado por esse provedor. Com um modelo neste computador, nada sai.
quillui-memory-warn-send = Enviar a { $provider }
quillui-memory-deleted = Lembrança apagada. Quill não a usa mais.
quillui-memory-options = Opções da memória
quillui-memory-reach = Como escrevo para cada pessoa
quillui-memory-reach-desc = Fica salvo na primeira vez que você escolhe
quillui-memory-reach-forget = Esquecer
