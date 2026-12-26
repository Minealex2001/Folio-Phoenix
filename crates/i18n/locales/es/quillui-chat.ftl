# Quill: interfaz.

quillui-chat-temp-banner = Temporal: no se guarda ni usa la memoria, y se borra al cerrarlo.
quillui-chat-handoff = Seguida desde el panel, junto a «{ $title }». La página sigue siendo el contexto.
quillui-chat-handoff-drop = Quitar la página
quillui-chat-handoff-drop-tip = Preguntar a toda la libreta, sin esta página como contexto
quillui-chat-open-notebook = Abre una libreta
quillui-chat-open-notebook-desc = Quill responde sobre la libreta abierta.
quillui-chat-locked = La libreta está bloqueada
quillui-chat-locked-desc = Desbloquéala para preguntar. Quill no lee nada mientras está bloqueada.
quillui-chat-turn-on = Encender Quill
quillui-chat-off = Quill está apagado
quillui-chat-off-desc = Con Quill apagado no se carga ningún modelo ni se indexa la libreta.
quillui-chat-gate-engine = Usar uno de este equipo
quillui-chat-gate-server = Ollama o LM Studio
quillui-chat-gate-key = Usar mi clave
quillui-chat-needs-model = Quill necesita un modelo
quillui-chat-needs-model-desc = Elige con qué piensa: un modelo en este equipo (privado, sin instalar nada) o tu clave de un proveedor.
quillui-chat-needs-key-desc = Elige un proveedor y pon tu clave.
quillui-chat-hello = ¿En qué te ayudo?
quillui-chat-ask-anything = Pregunta lo que quieras sobre «{ $name }». Quill busca en tus páginas, tareas, reuniones y eventos, y te dice de dónde lo saca.
quillui-chat-preparing = Preparando la respuesta…
quillui-chat-no-sources = Quill solo responde con lo que hay en la libreta. Prueba con otras palabras o añade la nota.
quillui-chat-cut = La respuesta se cortó: el modelo llegó a su límite de longitud.
quillui-chat-stopped = Detenido. Puedes seguir preguntando.
quillui-chat-web-opens = Se abre en el navegador.
quillui-chat-save-as-page = Guardar como página
quillui-chat-google-suggest = Sugerencia de búsqueda de Google. Se abre en el navegador.
quillui-chat-with-image = con la imagen
quillui-chat-with-images = con las imágenes
quillui-chat-and-what = y { $what }
quillui-chat-used-apps = Usó otras apps: { $apps }
quillui-chat-left-what = Salió del equipo: { $what }
quillui-chat-web-search = la búsqueda en { $engines }
quillui-chat-web-pages = { $count ->
        [one] 1 web
       *[other] { $count } webs
    }
quillui-chat-join-2 = { $a } y { $b }
quillui-chat-eg-who-local = { $provider } en este equipo
quillui-chat-eg-who-network = un servidor de tu red ({ $host })
quillui-chat-eg-via = Fue a { $host }, una dirección que pusiste tú en vez de la oficial de { $provider }.
quillui-chat-eg-sent-summary = Tu pregunta, las últimas de esta conversación y un resumen de las anteriores.
quillui-chat-eg-sent-all = Tu pregunta y las anteriores de esta conversación.
quillui-chat-eg-compacted = Para que cupiera, antes le envió los { $n } mensajes más antiguos para resumirlos.
quillui-chat-eg-passages = { $count ->
        [0] Ningún fragmento de la libreta (no encontró nada sobre ello).
        [one] 1 fragmento de esta libreta.
       *[other] { $count } fragmentos de esta libreta, no la libreta entera.
    }
quillui-chat-eg-open-page = Parte de la página abierta.
quillui-chat-eg-attached = { $count ->
        [one] Parte de la página que añadiste.
       *[other] Parte de las { $count } páginas que añadiste.
    }
quillui-chat-eg-images = { $count ->
        [one] La imagen que adjuntaste.
       *[other] Las { $count } imágenes que adjuntaste.
    }
quillui-chat-eg-read = { $count ->
        [0] La pregunta no salió de él.
        [one] La pregunta y el fragmento que leyó no salieron de él.
       *[other] La pregunta y los { $count } fragmentos que leyó no salieron de él.
    }
quillui-chat-eg-local-ran = El modelo ({ $model }) se ejecutó en este equipo. { $read }
quillui-chat-eg-model-local = local
quillui-chat-eg-ext-remote = { $aside ->
        [yes] Y, aparte, lo que permitiste enviar a { $names } (servidores remotos).
       *[no] Lo que permitiste enviar a { $names } (servidores remotos).
    }
quillui-chat-eg-ext-local = { $aside ->
        [yes] Y, aparte, lo que permitiste enviar a { $names } (programas de este equipo, que pueden conectarse a internet por su cuenta).
       *[no] Lo que permitiste enviar a { $names } (programas de este equipo, que pueden conectarse a internet por su cuenta).
    }
quillui-chat-eg-search = { $aside ->
        [yes] Y, aparte, las palabras que buscó Quill, a { $engines } (el buscador que elegiste).
       *[no] Las palabras que buscó Quill, a { $engines } (el buscador que elegiste).
    }
quillui-chat-eg-web-pages = { $count ->
        [one] La petición de 1 web que leyó Quill (solo su dirección; no se envía nada tuyo).
       *[other] Las peticiones de { $count } webs que leyó Quill (solo sus direcciones; no se envía nada tuyo).
    }
quillui-chat-eg-title-left = Qué salió, hacia { $who }:
quillui-chat-eg-title = Qué salió:
quillui-chat-eg-foot = Modelo: { $model }. El índice de la libreta se hizo en este equipo; no se envió.
quillui-chat-prov-embedded = El motor de Folio
quillui-chat-prov-fake = El proveedor de prueba
quillui-chat-prov-unknown = Un proveedor desconocido
quillui-chat-egress-local = Todo se quedó en este equipo
quillui-chat-egress-left = Salió del equipo: { $who }
quillui-chat-err-use-global = Usar la región Global
quillui-chat-err-change-key = Cambiar la clave
quillui-chat-err-rejected-key = { $name } rechazó la clave
quillui-chat-err-sign-in = Iniciar sesión
quillui-chat-err-copilot-signed-out = GitHub Copilot no tiene la sesión iniciada
quillui-chat-err-copilot-signed-out-body = Inicia sesión con tu cuenta de GitHub y vuelve a preguntar.
quillui-chat-err-check-copilot = Revisar Copilot
quillui-chat-err-copilot = No se pudo usar GitHub Copilot
quillui-chat-err-key-body = Falta la clave, no es válida o ya no tiene permiso. Cámbiala y vuelve a intentarlo.
quillui-chat-err-another-model = Otro modelo
quillui-chat-err-no-response = { $name } no responde
quillui-chat-err-no-response-body = ¿Está abierto? Quill lo busca en { $host }.
quillui-chat-err-offline = No hay conexión
quillui-chat-err-offline-body = No se pudo llegar a { $name }. Comprueba la conexión a internet. Con un modelo de este equipo, Quill funciona sin ella.
quillui-chat-err-choose-other = Elegir otro modelo
quillui-chat-err-model-missing = Falta el modelo
quillui-chat-err-model-missing-body = { $name } no tiene ese modelo.
quillui-chat-err-model-missing-named = { $name } no tiene el modelo «{ $model }».
quillui-chat-err-choose-model = Elegir un modelo
quillui-chat-err-quill-settings = Ajustes de Quill
quillui-chat-err-engine = El motor de Folio falló
quillui-chat-err-engine-body = No se pudo cargar o ejecutar el modelo en este equipo.
quillui-chat-err-wait = { $name } pide esperar
quillui-chat-err-wait-body = Has llegado al límite de peticiones o de gasto de tu cuenta. Prueba dentro de un rato.
quillui-chat-err-compact = Compactar ahora
quillui-chat-err-new-chat = Conversación nueva
quillui-chat-err-too-big = No cabe en el modelo
quillui-chat-err-cancelled = Cancelado
quillui-chat-err-ask-again = Preguntar otra vez
quillui-chat-err-unfinished = La respuesta no terminó
quillui-chat-err-returned = { $name } devolvió un error
quillui-chat-err-returned-body = No pudo responder a esta pregunta.
quillui-chat-send-busy = Quill está terminando de contestar en otra conversación
quillui-chat-stop = Detener
quillui-chat-send-tip = Preguntar (Intro). Mayús+Intro: otra línea
quillui-chat-open-label = Abierta
quillui-chat-open-remove-tip = Quitar la página abierta: preguntar sin ella
quillui-chat-notebook = Libreta
quillui-chat-page-remove-tip = Quitar esta página de la conversación
quillui-chat-dict-stop-tip = Parar y escribir lo dictado (Esc)
quillui-chat-dict-transcribing = Transcribiendo en tu equipo…
quillui-chat-dict-tip = Dictar: se transcribe en tu equipo y no se envía solo
quillui-chat-attach-tip = Adjuntar una imagen o una página
quillui-chat-mention-tip = Añadir una página (@)
quillui-chat-temporary = Temporal
quillui-chat-foot-pages = { $count ->
        [one] 1 página
       *[other] { $count } páginas
    }
quillui-chat-foot-images = { $count ->
        [one] 1 imagen
       *[other] { $count } imágenes
    }
quillui-chat-foot-rest = { $parts } · y el resto de la libreta
quillui-chat-foot-recording = Grabando una reunión: el índice espera
quillui-chat-download = Descargar
quillui-chat-preparing-img = Preparando…
quillui-chat-view-larger = Ver más grande
quillui-chat-remove-image = Quitar la imagen
quillui-chat-open-page = Abrir la página
quillui-chat-ghost-tip = Añadir la página abierta como contexto
quillui-chat-ghost-label = Página abierta · clic para añadir
quillui-chat-dict-listening = { $clock } · Escuchando… se transcribe en tu equipo
quillui-chat-vision-yes = También puedes pegarla o arrastrarla
quillui-chat-vision-downloading = Descargando la parte de visión ({ $mb } MB)…
quillui-chat-vision-download = Descargar antes la parte de visión ({ $mb } MB)
quillui-chat-menu-image = Imagen…
quillui-chat-menu-page = Página…
quillui-chat-menu-page-sub = Buscar en la libreta
quillui-chat-menu-open-page = Página abierta
quillui-chat-pages-head = PÁGINAS
quillui-chat-pages-searching = Buscando páginas…
quillui-chat-pages-none = Ninguna página se llama así
quillui-chat-pick-open-path = { $path } · abierta
quillui-chat-key-enter = Intro
quillui-chat-viewer-hint = { $label } · { $w }×{ $h } · clic o Esc para cerrar

# Plan (quill/plan_view.rs)
quillui-chat-plan = Plan
quillui-chat-plan-tip = Quill propone los pasos antes de tocar nada
quillui-chat-plan-done = Plan hecho
quillui-chat-plan-dropped = Plan descartado
quillui-chat-plan-halted = Plan a medias
quillui-chat-plan-steps = { $count ->
    [one] 1 paso
   *[other] { $count } pasos
}
quillui-chat-plan-at = { $at } de { $count }
quillui-chat-plan-change = Pide un cambio…
quillui-chat-plan-go = Hacerlo
quillui-chat-plan-resume = Seguir
quillui-chat-plan-back = Recuperar
quillui-chat-plan-go-question = Haz el plan
quillui-chat-plan-small = Este modelo no puede cambiar la libreta. Elige otro para hacer el plan.
quillui-chat-plan-drop = Descartar

# Flujos (quill/flows_view.rs)
quillui-chat-flows = Flujos
quillui-chat-flows-none = Peticiones guardadas que se lanzan con un clic.
quillui-chat-flow-new = Nuevo
quillui-chat-flow-name = Nombre
quillui-chat-flow-prompt = Qué tiene que hacer. Escribe entre llaves, {"{{"}así{"}}"}, lo que cambia cada vez.
quillui-chat-flow-plan = Enseñar el plan antes
quillui-chat-flow-deleted = «{ $name }» eliminado
quillui-chat-flow-add = Añadir
quillui-chat-flow-edit = Editar
quillui-chat-flow-go = Lanzar
quillui-chat-flow-start = Empezar
quillui-chat-flow-from = Guardar como flujo
quillui-chat-flow-word-person = persona
quillui-chat-flow-word-language = idioma
quillui-chat-flow-week = Resumen de la semana
quillui-chat-flow-week-prompt = Repasa mis tareas y páginas de los últimos siete días y crea una página con lo hecho y lo pendiente.
quillui-chat-flow-minutes = Acta para
quillui-chat-flow-minutes-prompt = Escribe el acta de la reunión abierta para { $person }: decisiones, tareas y fechas.
quillui-chat-flow-translate = Traducir la página
quillui-chat-flow-translate-prompt = Traduce la página abierta al { $language } en una página nueva, con el mismo formato.
quillui-chat-thinking = Pensando…
quillui-chat-thought = Pensamiento
quillui-chat-plan-tools-off = Las herramientas de Quill están apagadas. Enciéndelas en Ajustes › Quill para hacer el plan.
