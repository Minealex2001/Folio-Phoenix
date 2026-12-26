# Quill: interfaz.

quillui-chat-temp-banner = Temporal: no es desa ni fa servir la memòria, i s'esborra en tancar-lo.
quillui-chat-handoff = Continuada des del tauler, al costat de «{ $title }». La pàgina continua sent el context.
quillui-chat-handoff-drop = Treu la pàgina
quillui-chat-handoff-drop-tip = Pregunta a tota la llibreta, sense aquesta pàgina com a context
quillui-chat-open-notebook = Obre una llibreta
quillui-chat-open-notebook-desc = Quill respon sobre la llibreta oberta.
quillui-chat-locked = La llibreta està bloquejada
quillui-chat-locked-desc = Desbloqueja-la per preguntar. Quill no llegeix res mentre està bloquejada.
quillui-chat-turn-on = Engega Quill
quillui-chat-off = Quill està apagat
quillui-chat-off-desc = Amb Quill apagat no es carrega cap model ni s'indexa la llibreta.
quillui-chat-gate-engine = Fes-ne servir un d'aquest equip
quillui-chat-gate-server = Ollama o LM Studio
quillui-chat-gate-key = Fes servir la meva clau
quillui-chat-needs-model = Quill necessita un model
quillui-chat-needs-model-desc = Tria amb què pensa: un model en aquest equip (privat, sense instal·lar res) o la clau d'un proveïdor.
quillui-chat-needs-key-desc = Tria un proveïdor i posa la teva clau.
quillui-chat-hello = En què t'ajudo?
quillui-chat-ask-anything = Pregunta el que vulguis sobre «{ $name }». Quill busca a les teves pàgines, tasques, reunions i esdeveniments, i et diu d'on ho treu.
quillui-chat-preparing = Preparant la resposta…
quillui-chat-no-sources = Quill només respon amb el que hi ha a la llibreta. Prova amb altres paraules o afegeix la nota.
quillui-chat-cut = La resposta s'ha tallat: el model ha arribat al límit de longitud.
quillui-chat-stopped = Aturat. Pots continuar preguntant.
quillui-chat-web-opens = S'obre al navegador.
quillui-chat-save-as-page = Desa com a pàgina
quillui-chat-google-suggest = Suggeriment de cerca de Google. S'obre al navegador.
quillui-chat-with-image = amb la imatge
quillui-chat-with-images = amb les imatges
quillui-chat-and-what = i { $what }
quillui-chat-used-apps = Ha fet servir altres apps: { $apps }
quillui-chat-left-what = Ha sortit de l'equip: { $what }
quillui-chat-web-search = la cerca a { $engines }
quillui-chat-web-pages = { $count ->
        [one] 1 web
       *[other] { $count } webs
    }
quillui-chat-join-2 = { $a } i { $b }
quillui-chat-eg-who-local = { $provider } en aquest equip
quillui-chat-eg-who-network = un servidor de la teva xarxa ({ $host })
quillui-chat-eg-via = Ha anat a { $host }, una adreça que vas posar tu en lloc de l'oficial de { $provider }.
quillui-chat-eg-sent-summary = La teva pregunta, les últimes d'aquesta conversa i un resum de les anteriors.
quillui-chat-eg-sent-all = La teva pregunta i les anteriors d'aquesta conversa.
quillui-chat-eg-compacted = Perquè hi cabés, abans li ha enviat els { $n } missatges més antics per resumir-los.
quillui-chat-eg-passages = { $count ->
        [0] Cap fragment de la llibreta (no hi ha trobat res sobre això).
        [one] 1 fragment d'aquesta llibreta.
       *[other] { $count } fragments d'aquesta llibreta, no la llibreta sencera.
    }
quillui-chat-eg-open-page = Part de la pàgina oberta.
quillui-chat-eg-attached = { $count ->
        [one] Part de la pàgina que has afegit.
       *[other] Part de les { $count } pàgines que has afegit.
    }
quillui-chat-eg-images = { $count ->
        [one] La imatge que has adjuntat.
       *[other] Les { $count } imatges que has adjuntat.
    }
quillui-chat-eg-read = { $count ->
        [0] La pregunta no n'ha sortit.
        [one] La pregunta i el fragment que ha llegit no n'han sortit.
       *[other] La pregunta i els { $count } fragments que ha llegit no n'han sortit.
    }
quillui-chat-eg-local-ran = El model ({ $model }) s'ha executat en aquest equip. { $read }
quillui-chat-eg-model-local = local
quillui-chat-eg-ext-remote = { $aside ->
        [yes] I, a part, el que has permès enviar a { $names } (servidors remots).
       *[no] El que has permès enviar a { $names } (servidors remots).
    }
quillui-chat-eg-ext-local = { $aside ->
        [yes] I, a part, el que has permès enviar a { $names } (programes d'aquest equip, que poden connectar-se a internet pel seu compte).
       *[no] El que has permès enviar a { $names } (programes d'aquest equip, que poden connectar-se a internet pel seu compte).
    }
quillui-chat-eg-search = { $aside ->
        [yes] I, a part, les paraules que ha buscat Quill, a { $engines } (el cercador que vas triar).
       *[no] Les paraules que ha buscat Quill, a { $engines } (el cercador que vas triar).
    }
quillui-chat-eg-web-pages = { $count ->
        [one] La petició d'1 web que ha llegit Quill (només la seva adreça; no s'envia res teu).
       *[other] Les peticions de { $count } webs que ha llegit Quill (només les seves adreces; no s'envia res teu).
    }
quillui-chat-eg-title-left = Què ha sortit, cap a { $who }:
quillui-chat-eg-title = Què ha sortit:
quillui-chat-eg-foot = Model: { $model }. L'índex de la llibreta s'ha fet en aquest equip; no s'ha enviat.
quillui-chat-prov-embedded = El motor de Folio
quillui-chat-prov-fake = El proveïdor de prova
quillui-chat-prov-unknown = Un proveïdor desconegut
quillui-chat-egress-local = Tot s'ha quedat en aquest equip
quillui-chat-egress-left = Ha sortit de l'equip: { $who }
quillui-chat-err-use-global = Fes servir la regió Global
quillui-chat-err-change-key = Canvia la clau
quillui-chat-err-rejected-key = { $name } ha rebutjat la clau
quillui-chat-err-sign-in = Inicia la sessió
quillui-chat-err-copilot-signed-out = GitHub Copilot no té la sessió iniciada
quillui-chat-err-copilot-signed-out-body = Inicia la sessió amb el teu compte de GitHub i torna a preguntar.
quillui-chat-err-check-copilot = Revisa Copilot
quillui-chat-err-copilot = No s'ha pogut fer servir GitHub Copilot
quillui-chat-err-key-body = Falta la clau, no és vàlida o ja no té permís. Canvia-la i torna-ho a provar.
quillui-chat-err-another-model = Un altre model
quillui-chat-err-no-response = { $name } no respon
quillui-chat-err-no-response-body = Està obert? Quill el busca a { $host }.
quillui-chat-err-offline = No hi ha connexió
quillui-chat-err-offline-body = No s'ha pogut arribar a { $name }. Comprova la connexió a internet. Amb un model d'aquest equip, Quill funciona sense.
quillui-chat-err-choose-other = Tria un altre model
quillui-chat-err-model-missing = Falta el model
quillui-chat-err-model-missing-body = { $name } no té aquest model.
quillui-chat-err-model-missing-named = { $name } no té el model «{ $model }».
quillui-chat-err-choose-model = Tria un model
quillui-chat-err-quill-settings = Configuració de Quill
quillui-chat-err-engine = El motor de Folio ha fallat
quillui-chat-err-engine-body = No s'ha pogut carregar o executar el model en aquest equip.
quillui-chat-err-wait = { $name } demana esperar
quillui-chat-err-wait-body = Has arribat al límit de peticions o de despesa del teu compte. Prova-ho d'aquí a una estona.
quillui-chat-err-compact = Compacta ara
quillui-chat-err-new-chat = Conversa nova
quillui-chat-err-too-big = No hi cap al model
quillui-chat-err-cancelled = Cancel·lat
quillui-chat-err-ask-again = Torna a preguntar
quillui-chat-err-unfinished = La resposta no ha acabat
quillui-chat-err-returned = { $name } ha retornat un error
quillui-chat-err-returned-body = No ha pogut respondre aquesta pregunta.
quillui-chat-send-busy = Quill està acabant de contestar en una altra conversa
quillui-chat-stop = Atura
quillui-chat-send-tip = Pregunta (Retorn). Maj+Retorn: una altra línia
quillui-chat-open-label = Oberta
quillui-chat-open-remove-tip = Treu la pàgina oberta: pregunta sense ella
quillui-chat-notebook = Llibreta
quillui-chat-page-remove-tip = Treu aquesta pàgina de la conversa
quillui-chat-dict-stop-tip = Atura i escriu el que s'ha dictat (Esc)
quillui-chat-dict-transcribing = Transcrivint al teu equip…
quillui-chat-dict-tip = Dicta: es transcriu al teu equip i no s'envia sol
quillui-chat-attach-tip = Adjunta una imatge o una pàgina
quillui-chat-mention-tip = Afegeix una pàgina (@)
quillui-chat-temporary = Temporal
quillui-chat-foot-pages = { $count ->
        [one] 1 pàgina
       *[other] { $count } pàgines
    }
quillui-chat-foot-images = { $count ->
        [one] 1 imatge
       *[other] { $count } imatges
    }
quillui-chat-foot-rest = { $parts } · i la resta de la llibreta
quillui-chat-foot-recording = Gravant una reunió: l'índex espera
quillui-chat-download = Baixa
quillui-chat-preparing-img = Preparant…
quillui-chat-view-larger = Mostra més gran
quillui-chat-remove-image = Treu la imatge
quillui-chat-open-page = Obre la pàgina
quillui-chat-ghost-tip = Afegeix la pàgina oberta com a context
quillui-chat-ghost-label = Pàgina oberta · fes clic per afegir-la
quillui-chat-dict-listening = { $clock } · Escoltant… es transcriu al teu equip
quillui-chat-vision-yes = També la pots enganxar o arrossegar
quillui-chat-vision-downloading = Baixant la part de visió ({ $mb } MB)…
quillui-chat-vision-download = Baixa abans la part de visió ({ $mb } MB)
quillui-chat-menu-image = Imatge…
quillui-chat-menu-page = Pàgina…
quillui-chat-menu-page-sub = Busca a la llibreta
quillui-chat-menu-open-page = Pàgina oberta
quillui-chat-pages-head = PÀGINES
quillui-chat-pages-searching = Buscant pàgines…
quillui-chat-pages-none = Cap pàgina es diu així
quillui-chat-pick-open-path = { $path } · oberta
quillui-chat-key-enter = Retorn
quillui-chat-viewer-hint = { $label } · { $w }×{ $h } · fes clic o Esc per tancar

# Plan (quill/plan_view.rs)
quillui-chat-plan = Pla
quillui-chat-plan-tip = Quill proposa els passos abans de tocar res
quillui-chat-plan-done = Pla fet
quillui-chat-plan-dropped = Pla descartat
quillui-chat-plan-halted = Pla a mitges
quillui-chat-plan-steps = { $count ->
    [one] 1 pas
   *[other] { $count } passos
}
quillui-chat-plan-at = { $at } de { $count }
quillui-chat-plan-change = Demana un canvi…
quillui-chat-plan-go = Fes-ho
quillui-chat-plan-resume = Continua
quillui-chat-plan-back = Recupera
quillui-chat-plan-go-question = Fes el pla
quillui-chat-plan-small = Aquest model no pot canviar la llibreta. Tria'n un altre per fer el pla.
quillui-chat-plan-drop = Descarta

# Flujos (quill/flows_view.rs)
quillui-chat-flows = Fluxos
quillui-chat-flows-none = Peticions desades que es llancen amb un clic.
quillui-chat-flow-new = Nou
quillui-chat-flow-name = Nom
quillui-chat-flow-prompt = Què ha de fer. Escriu entre claus, {"{{"}així{"}}"}, el que canvia cada vegada.
quillui-chat-flow-plan = Mostra abans el pla
quillui-chat-flow-deleted = «{ $name }» suprimit
quillui-chat-flow-add = Afegeix
quillui-chat-flow-edit = Edita
quillui-chat-flow-go = Llança
quillui-chat-flow-start = Comença
quillui-chat-flow-from = Desa com a flux
quillui-chat-flow-word-person = persona
quillui-chat-flow-word-language = idioma
quillui-chat-flow-week = Resum de la setmana
quillui-chat-flow-week-prompt = Repassa les meves tasques i pàgines dels últims set dies i crea una pàgina amb el que s'ha fet i el que queda pendent.
quillui-chat-flow-minutes = Acta per a
quillui-chat-flow-minutes-prompt = Escriu l'acta de la reunió oberta per a { $person }: decisions, tasques i dates.
quillui-chat-flow-translate = Tradueix la pàgina
quillui-chat-flow-translate-prompt = Tradueix la pàgina oberta a l'idioma { $language } en una pàgina nova, amb el mateix format.
quillui-chat-thinking = Pensant…
quillui-chat-thought = Pensament
quillui-chat-plan-tools-off = Les eines de Quill estan apagades. Encén-les a Configuració › Quill per fer el pla.
