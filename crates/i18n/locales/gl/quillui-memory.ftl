# Quill: interfaz.

quillui-memory-f-all = Todo
quillui-memory-f-chat = Chats
quillui-memory-f-page = Notas
quillui-memory-f-meeting = Reunións
quillui-memory-f-import = Importados
quillui-memory-f-manual = A man
quillui-memory-f-pinned = Fixados
quillui-memory-o-chat = Dun chat
quillui-memory-o-page-named = De «{ $label }»
quillui-memory-o-page = Dunha nota
quillui-memory-o-meeting = Dunha reunión
quillui-memory-o-import-named = Importado de { $label }
quillui-memory-o-import = Importado doutra IA
quillui-memory-o-manual = Engadido a man
quillui-memory-fake-provider = o provedor de proba
quillui-memory-learnt-extracted = Extraído con { $name }
quillui-memory-learnt = Aprendido con { $name }
quillui-memory-day-today = hoxe
quillui-memory-day-yesterday = onte
quillui-memory-g-pinned = Fixados
quillui-memory-g-recent = Recentes
quillui-memory-g-older = Anteriores
quillui-memory-err-no-notebook = non hai ningunha libreta aberta
quillui-memory-err-timeout = a libreta non respondeu a tempo
quillui-memory-fail-edit = Non se puido corrixir o recordo.
quillui-memory-fail-pin = Non se puido fixar o recordo.
quillui-memory-fail-delete = Non se puido borrar o recordo.
quillui-memory-fail-restore = Non se puido recuperar o recordo.
quillui-memory-fail-add = Non se puido engadir o recordo.
quillui-memory-fail-other = Non se puido facer o cambio.
quillui-memory-learnt-bar = { $count ->
        [one] Quill aprendeu 1 cousa nova { $from }. Están marcadas como novas.
       *[other] Quill aprendeu { $count } cousas novas { $from }. Están marcadas como novas.
    }
quillui-memory-from-chat = dun chat
quillui-memory-from-page-named = de «{ $label }»
quillui-memory-from-page = dunha nota
quillui-memory-from-meeting = dunha reunión
quillui-memory-toast-edited = Recordo corrixido. Quill xa usa a versión nova.
quillui-memory-toast-pinned = Fixado: Quill terao sempre presente.
quillui-memory-toast-unpinned = Xa non está fixado.
quillui-memory-toast-added = Recordo engadido. Quill xa o ten en conta.
quillui-memory-toast-no-chat = Esa conversa xa non existe.
quillui-memory-toast-no-meeting = Esa reunión xa non está na libreta.
quillui-memory-toast-learning-on = Quill aprende { $what }.
quillui-memory-toast-learning-off = Quill deixa de aprender { $what }. O que xa sabe queda.
quillui-memory-what-chats = dos chats
quillui-memory-what-pages = das notas
quillui-memory-what-meetings = das reunións
quillui-memory-crumb = Memoria
quillui-memory-title = Memoria de Quill
quillui-memory-intro = O que Quill sabe de ti e de «{ $name }». Apréndeo só dos teus chats, as túas notas e as túas reunións. Aquí velo, corríxelo ou bórralo; se un recordo está mal, Quill deixa de usalo en canto o cambias.
quillui-memory-empty-filter = Non hai recordos en «{ $filter }».
quillui-memory-empty-search = Nada na memoria coincide con «{ $query }».
quillui-memory-empty-search-filter = Nada na memoria coincide con «{ $query }» con este filtro.
quillui-memory-count = { $count ->
        [0] Memoria baleira
        [one] 1 recordo
       *[other] { $count } recordos
    }
quillui-memory-learning = Quill está aprendendo…
quillui-memory-paused-busy = A aprendizaxe está en pausa: o equipo está ocupado con outro programa.
quillui-memory-results = { $count ->
        [one] 1 resultado
       *[other] { $count } resultados
    }
quillui-memory-add-title = Engadir un recordo
quillui-memory-add-hint = Intro garda · Esc cancela. Un feito por recordo, que se entenda só.
quillui-memory-edit-hint = Intro garda · Esc cancela
quillui-memory-open-chat = Abrir o chat «{ $label }»
quillui-memory-open-meeting = Abrir a reunión «{ $label }»
quillui-memory-open-origin = Abrir a orixe
quillui-memory-edited-by-you = corrixido por ti
quillui-memory-new = Novo
quillui-memory-unpin = Deixar de fixar
quillui-memory-pin = Fixar: Quill teno sempre presente
quillui-memory-correct = Corrixir
quillui-memory-ph-search = Buscar na memoria…
quillui-memory-ph-add = Algo que Quill deba saber de ti…
quillui-memory-ph-edit = O recordo corrixido
quillui-memory-close-notice = Pechar o aviso
quillui-memory-show-more = Amosar máis ({ $rest })
quillui-memory-clear-search = Borrar a busca
quillui-memory-add-btn-tip = Engadir un recordo a man
quillui-memory-empty-chat = Falar con Quill
quillui-memory-empty-add = Engadir un a man
quillui-memory-empty-import = Importar doutra IA
quillui-memory-empty-title = Quill aínda non lembra nada desta libreta
quillui-memory-empty-desc = Irá aprendendo só dos teus chats, as túas notas e as túas reunións: quen leva que, que se decidiu, como che gusta traballar. Todo aparecerá aquí coa súa orixe, para que o corrixas ou o borres.
quillui-memory-card-learns = Aprende de
quillui-memory-card-learns-desc = Apaga unha fonte e Quill deixa de aprender dela. O que xa sabe queda ata que o borres.
quillui-memory-learns-off = Quill está apagado ou sen modelo: non aprende nada ata que o configures.
quillui-memory-learns-no-model = Non aprende: falta un modelo. Pode ser deste equipo ou da nube.
quillui-memory-learns-needs-far = Aprende cun modelo da nube ou coa túa clave.
quillui-memory-learn-with = Aprender con { $name }
quillui-memory-learn-trouble = Agora non pode aprender: { $error } Tentarao máis tarde.
quillui-memory-card-import = Importar doutra IA
quillui-memory-card-import-desc = Trae o que ChatGPT, Claude ou Gemini lembran de ti. Ves a lista antes de gardar nada.
quillui-memory-card-stored = Onde se garda
quillui-memory-card-stored-desc = Dentro de «{ $name }», cifrada con ela. Outra libreta ten a súa propia memoria e Quill non mestura as dúas. Viaxa coas copias de seguranza.
quillui-memory-card-uses = Como a usa
quillui-memory-card-uses-desc = Quill busca na memoria igual que nas túas páxinas e cítaa cando a usa. Os recordos fixados tenos sempre presentes. Nun chat temporal non a usa nin a amplía.
quillui-memory-settings-btn = Axustes da memoria
quillui-memory-src-off-cloud = apagado: sairía cara a { $provider }
quillui-memory-warn = Para aprender { $what }, Quill enviará o seu texto a { $provider }. Sae do equipo e trátao ese provedor. Cun modelo neste equipo non sae nada.
quillui-memory-warn-send = Enviar a { $provider }
quillui-memory-deleted = Recordo borrado. Quill xa non o usa.
quillui-memory-options = Opcións da memoria
quillui-memory-reach = Como lle escribo a cada persoa
quillui-memory-reach-desc = Gárdase a primeira vez que elixes
quillui-memory-reach-forget = Esquecer
