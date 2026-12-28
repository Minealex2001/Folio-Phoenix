# Quill (parte de la libreta): fechas, recuerdos y textos sueltos.

# Se añade tras un día: «lunes, 14 de diciembre de 2026 a las 10:30».
quillcore-day-at = { $day } ás { $time }

quillcore-memory-from-chat = dun chat
quillcore-memory-from-note = da nota
quillcore-memory-from-meeting = da reunión
quillcore-memory-manual = engadido á man
quillcore-memory-from = de
quillcore-memory-origin = { $what } «{ $label }»
quillcore-memory-title = Recordo { $origin }

# Memoria automática (las instrucciones al modelo están en inglés en crates/quill/src/memory.rs).

quillcore-memory-store-error = Non se puido ler ou gardar a memoria

# Quill y la web
quillcore-web-searching = Buscando na web «{ $query }»
quillcore-web-reading = Lendo { $site }
quillcore-web-reading-page = Lendo unha web

# El bucle de herramientas
quillcore-agent-no-tools = Este modelo non pode facer cambios; só responde.
quillcore-agent-max-steps = Quill detívose tras { $count } roldas de ferramentas sen rematar. Se fai falta, pídello de novo con máis detalle.
quillcore-agent-provider-search = a busca do provedor
quillcore-embeddings-unexpected = O modelo de embeddings devolveu unha resposta inesperada

# -- Quill Cloud --
quillcore-cloud-in-eu = { $name } (UE)
quillcore-cloud-at-home = { $name } (no teu servidor)
quillcore-cloud-no-ink = Non queda tinta
quillcore-cloud-no-today = Por hoxe non che quedan respostas
quillcore-cloud-no-many = Agarda a que rematen as outras respostas
quillcore-cloud-no-busy = Quill Cloud non pode contestar agora
quillcore-cloud-no-eu = Ninguén da Unión Europea pode contestar agora
quillcore-cloud-no-allow = Falta o teu permiso para quen pode contestar
quillcore-cloud-no-long = A pregunta non cabe
quillcore-cloud-no-model = Esa opción xa non existe
quillcore-cloud-no-refused = Quill Cloud non puido con esta pregunta
quillcore-cloud-no-cut = A resposta cortouse
quillcore-cloud-signed-out = Entra en Folio Cloud para usar Quill Cloud
quillcore-cloud-offline = Non se puido chegar a Quill Cloud
quillcore-cloud-none = Sen tinta
quillcore-cloud-left = { $n ->
    [one] Queda 1 pinga de tinta
   *[other] Quedan { $shown } pingas de tinta
}
quillcore-cloud-left-today = { $n ->
    [one] Queda 1 resposta hoxe
   *[other] Quedan { $n } respostas hoxe
}
quillcore-cloud-more = O { $date } terás { $n } máis.
quillcore-cloud-home = No teu servidor
quillcore-cloud-eu = Unión Europea
quillcore-cloud-out-eu = Fóra da UE
quillcore-cloud-keeps-nothing = non garda nada
quillcore-cloud-keeps-some = pode gardalo un tempo
quillcore-cloud-not-sent = A túa pregunta non se enviou.
quillcore-pictures-cost = { $n ->
    [one] 1 pinga
   *[other] { $shown } pingas
 } · quedan { $left }
quillcore-pictures-stopping = { $n ->
    [one] Se a paras, gasta igual a súa pinga.
   *[other] Se a paras, gasta igual as súas { $shown } pingas.
 }
quillcore-pictures-drops = { $n ->
    [one] 1 pinga
   *[other] { $shown } pingas
 }
quillcore-pictures-no-limit = Sen límite
quillcore-pictures-no-model = Esta clave non ten ningún modelo que debuxe.
quillcore-tools-picture = Preparando unha imaxe

# -- Asistente --
quillcore-reach-other = Outra aplicación
quillcore-reach-nobody = Falta o nome da persoa
quillcore-web-ask = Busco en internet?
quillcore-web-ask-page = Abro esta páxina?
quillcore-web-ask-note = Só lle chega o que se busca.
quillcore-web-ask-note-city = Só lle chega o que se busca e a cidade.
