# Quill: interfaz.

quillui-chat-temp-banner = Temporal: non se garda nin usa a memoria, e bórrase ao pechalo.
quillui-chat-handoff = Seguida desde o panel, xunto a «{ $title }». A páxina segue sendo o contexto.
quillui-chat-handoff-drop = Quitar a páxina
quillui-chat-handoff-drop-tip = Preguntar a toda a libreta, sen esta páxina como contexto
quillui-chat-open-notebook = Abre unha libreta
quillui-chat-open-notebook-desc = Quill responde sobre a libreta aberta.
quillui-chat-locked = A libreta está bloqueada
quillui-chat-locked-desc = Desbloquéaa para preguntar. Quill non le nada mentres está bloqueada.
quillui-chat-turn-on = Acender Quill
quillui-chat-off = Quill está apagado
quillui-chat-off-desc = Con Quill apagado non se carga ningún modelo nin se indexa a libreta.
quillui-chat-gate-engine = Usar un deste equipo
quillui-chat-gate-server = Ollama ou LM Studio
quillui-chat-gate-key = Usar a miña clave
quillui-chat-needs-model = Quill necesita un modelo
quillui-chat-needs-model-desc = Escolle con que pensa: un modelo neste equipo (privado, sen instalar nada) ou a túa clave dun provedor.
quillui-chat-needs-key-desc = Escolle un provedor e pon a túa clave.
quillui-chat-hello = En que te axudo?
quillui-chat-ask-anything = Pregunta o que queiras sobre «{ $name }». Quill busca nas túas páxinas, tarefas, reunións e eventos, e dinche de onde o saca.
quillui-chat-preparing = Preparando a resposta…
quillui-chat-no-sources = Quill só responde co que hai na libreta. Proba con outras palabras ou engade a nota.
quillui-chat-cut = A resposta cortouse: o modelo chegou ao seu límite de lonxitude.
quillui-chat-stopped = Detido. Podes seguir preguntando.
quillui-chat-web-opens = Ábrese no navegador.
quillui-chat-save-as-page = Gardar como páxina
quillui-chat-google-suggest = Suxestión de busca de Google. Ábrese no navegador.
quillui-chat-with-image = coa imaxe
quillui-chat-with-images = coas imaxes
quillui-chat-and-what = e { $what }
quillui-chat-used-apps = Usou outras aplicacións: { $apps }
quillui-chat-left-what = Saíu do equipo: { $what }
quillui-chat-web-search = a busca en { $engines }
quillui-chat-web-pages = { $count ->
        [one] 1 web
       *[other] { $count } webs
    }
quillui-chat-join-2 = { $a } e { $b }
quillui-chat-eg-who-local = { $provider } neste equipo
quillui-chat-eg-who-network = un servidor da túa rede ({ $host })
quillui-chat-eg-via = Foi a { $host }, un enderezo que puxeches ti en vez do oficial de { $provider }.
quillui-chat-eg-sent-summary = A túa pregunta, as últimas desta conversa e un resumo das anteriores.
quillui-chat-eg-sent-all = A túa pregunta e as anteriores desta conversa.
quillui-chat-eg-compacted = Para que collese, antes envioulle as { $n } mensaxes máis antigas para resumilas.
quillui-chat-eg-passages = { $count ->
        [0] Ningún fragmento da libreta (non atopou nada sobre iso).
        [one] 1 fragmento desta libreta.
       *[other] { $count } fragmentos desta libreta, non a libreta enteira.
    }
quillui-chat-eg-open-page = Parte da páxina aberta.
quillui-chat-eg-attached = { $count ->
        [one] Parte da páxina que engadiches.
       *[other] Parte das { $count } páxinas que engadiches.
    }
quillui-chat-eg-images = { $count ->
        [one] A imaxe que anexaches.
       *[other] As { $count } imaxes que anexaches.
    }
quillui-chat-eg-read = { $count ->
        [0] A pregunta non saíu del.
        [one] A pregunta e o fragmento que leu non saíron del.
       *[other] A pregunta e os { $count } fragmentos que leu non saíron del.
    }
quillui-chat-eg-local-ran = O modelo ({ $model }) executouse neste equipo. { $read }
quillui-chat-eg-model-local = local
quillui-chat-eg-ext-remote = { $aside ->
        [yes] E, á parte, o que permitiches enviar a { $names } (servidores remotos).
       *[no] O que permitiches enviar a { $names } (servidores remotos).
    }
quillui-chat-eg-ext-local = { $aside ->
        [yes] E, á parte, o que permitiches enviar a { $names } (programas deste equipo, que poden conectarse a internet pola súa conta).
       *[no] O que permitiches enviar a { $names } (programas deste equipo, que poden conectarse a internet pola súa conta).
    }
quillui-chat-eg-search = { $aside ->
        [yes] E, á parte, as palabras que buscou Quill, a { $engines } (o buscador que escolliches).
       *[no] As palabras que buscou Quill, a { $engines } (o buscador que escolliches).
    }
quillui-chat-eg-web-pages = { $count ->
        [one] A petición de 1 web que leu Quill (só o seu enderezo; non se envía nada teu).
       *[other] As peticións de { $count } webs que leu Quill (só os seus enderezos; non se envía nada teu).
    }
quillui-chat-eg-title-left = Que saíu, cara a { $who }:
quillui-chat-eg-title = Que saíu:
quillui-chat-eg-foot = Modelo: { $model }. O índice da libreta fíxose neste equipo; non se enviou.
quillui-chat-prov-embedded = O motor de Folio
quillui-chat-prov-fake = O provedor de proba
quillui-chat-prov-unknown = Un provedor descoñecido
quillui-chat-egress-local = Todo quedou neste equipo
quillui-chat-egress-left = Saíu do equipo: { $who }
quillui-chat-err-use-global = Usar a rexión Global
quillui-chat-err-change-key = Cambiar a clave
quillui-chat-err-rejected-key = { $name } rexeitou a clave
quillui-chat-err-sign-in = Iniciar sesión
quillui-chat-err-copilot-signed-out = GitHub Copilot non ten a sesión iniciada
quillui-chat-err-copilot-signed-out-body = Inicia sesión coa túa conta de GitHub e volve preguntar.
quillui-chat-err-check-copilot = Revisar Copilot
quillui-chat-err-copilot = Non se puido usar GitHub Copilot
quillui-chat-err-key-body = Falta a clave, non é válida ou xa non ten permiso. Cámbiaa e volve tentalo.
quillui-chat-err-another-model = Outro modelo
quillui-chat-err-no-response = { $name } non responde
quillui-chat-err-no-response-body = Está aberto? Quill búscao en { $host }.
quillui-chat-err-offline = Non hai conexión
quillui-chat-err-offline-body = Non se puido chegar a { $name }. Comproba a conexión a internet. Cun modelo deste equipo, Quill funciona sen ela.
quillui-chat-err-choose-other = Escoller outro modelo
quillui-chat-err-model-missing = Falta o modelo
quillui-chat-err-model-missing-body = { $name } non ten ese modelo.
quillui-chat-err-model-missing-named = { $name } non ten o modelo «{ $model }».
quillui-chat-err-choose-model = Escoller un modelo
quillui-chat-err-quill-settings = Axustes de Quill
quillui-chat-err-engine = O motor de Folio fallou
quillui-chat-err-engine-body = Non se puido cargar ou executar o modelo neste equipo.
quillui-chat-err-wait = { $name } pide esperar
quillui-chat-err-wait-body = Chegaches ao límite de peticións ou de gasto da túa conta. Proba dentro dun anaco.
quillui-chat-err-compact = Compactar agora
quillui-chat-err-new-chat = Conversa nova
quillui-chat-err-too-big = Non colle no modelo
quillui-chat-err-cancelled = Cancelado
quillui-chat-err-ask-again = Preguntar outra vez
quillui-chat-err-unfinished = A resposta non rematou
quillui-chat-err-returned = { $name } devolveu un erro
quillui-chat-err-returned-body = Non puido responder a esta pregunta.
quillui-chat-send-busy = Quill está rematando de contestar noutra conversa
quillui-chat-stop = Deter
quillui-chat-send-tip = Preguntar (Intro). Maiús+Intro: outra liña
quillui-chat-open-label = Aberta
quillui-chat-open-remove-tip = Quitar a páxina aberta: preguntar sen ela
quillui-chat-notebook = Libreta
quillui-chat-page-remove-tip = Quitar esta páxina da conversa
quillui-chat-dict-stop-tip = Parar e escribir o ditado (Esc)
quillui-chat-dict-transcribing = Transcribindo no teu equipo…
quillui-chat-dict-tip = Ditar: transcríbese no teu equipo e non se envía só
quillui-chat-attach-tip = Anexar unha imaxe ou unha páxina
quillui-chat-mention-tip = Engadir unha páxina (@)
quillui-chat-temporary = Temporal
quillui-chat-foot-pages = { $count ->
        [one] 1 páxina
       *[other] { $count } páxinas
    }
quillui-chat-foot-images = { $count ->
        [one] 1 imaxe
       *[other] { $count } imaxes
    }
quillui-chat-foot-rest = { $parts } · e o resto da libreta
quillui-chat-foot-recording = Gravando unha reunión: o índice agarda
quillui-chat-download = Descargar
quillui-chat-preparing-img = Preparando…
quillui-chat-view-larger = Ver máis grande
quillui-chat-remove-image = Quitar a imaxe
quillui-chat-open-page = Abrir a páxina
quillui-chat-ghost-tip = Engadir a páxina aberta como contexto
quillui-chat-ghost-label = Páxina aberta · clic para engadir
quillui-chat-dict-listening = { $clock } · Escoitando… transcríbese no teu equipo
quillui-chat-vision-yes = Tamén podes pegala ou arrastrala
quillui-chat-vision-downloading = Descargando a parte de visión ({ $mb } MB)…
quillui-chat-vision-download = Descargar antes a parte de visión ({ $mb } MB)
quillui-chat-menu-image = Imaxe…
quillui-chat-menu-page = Páxina…
quillui-chat-menu-page-sub = Buscar na libreta
quillui-chat-menu-open-page = Páxina aberta
quillui-chat-pages-head = PÁXINAS
quillui-chat-pages-searching = Buscando páxinas…
quillui-chat-pages-none = Ningunha páxina se chama así
quillui-chat-pick-open-path = { $path } · aberta
quillui-chat-key-enter = Intro
quillui-chat-viewer-hint = { $label } · { $w }×{ $h } · clic ou Esc para pechar

# Plan (quill/plan_view.rs)
quillui-chat-plan = Plan
quillui-chat-plan-tip = Quill propón os pasos antes de tocar nada
quillui-chat-plan-done = Plan feito
quillui-chat-plan-dropped = Plan descartado
quillui-chat-plan-halted = Plan a medias
quillui-chat-plan-steps = { $count ->
    [one] 1 paso
   *[other] { $count } pasos
}
quillui-chat-plan-at = { $at } de { $count }
quillui-chat-plan-change = Pide un cambio…
quillui-chat-plan-go = Facelo
quillui-chat-plan-resume = Seguir
quillui-chat-plan-back = Recuperar
quillui-chat-plan-go-question = Fai o plan
quillui-chat-plan-small = Este modelo non pode cambiar a libreta. Escolle outro para facer o plan.
quillui-chat-plan-drop = Descartar

# Flujos (quill/flows_view.rs)
quillui-chat-flows = Fluxos
quillui-chat-flows-none = Peticións gardadas que se lanzan cun clic.
quillui-chat-flow-new = Novo
quillui-chat-flow-name = Nome
quillui-chat-flow-prompt = Que ten que facer. Escribe entre chaves, {"{{"}así{"}}"}, o que cambia cada vez.
quillui-chat-flow-plan = Amosar o plan antes
quillui-chat-flow-deleted = «{ $name }» eliminado
quillui-chat-flow-add = Engadir
quillui-chat-flow-edit = Editar
quillui-chat-flow-go = Lanzar
quillui-chat-flow-start = Comezar
quillui-chat-flow-from = Gardar como fluxo
quillui-chat-flow-word-person = persoa
quillui-chat-flow-word-language = idioma
quillui-chat-flow-week = Resumo da semana
quillui-chat-flow-week-prompt = Repasa as miñas tarefas e páxinas dos últimos sete días e crea unha páxina co feito e o pendente.
quillui-chat-flow-minutes = Acta para
quillui-chat-flow-minutes-prompt = Escribe a acta da reunión aberta para { $person }: decisións, tarefas e datas.
quillui-chat-flow-translate = Traducir a páxina
quillui-chat-flow-translate-prompt = Traduce a páxina aberta ao { $language } nunha páxina nova, co mesmo formato.
quillui-chat-thinking = Pensando…
quillui-chat-thought = Pensamento
quillui-chat-plan-tools-off = As ferramentas de Quill están apagadas. Acéndeas en Axustes › Quill para facer o plan.
