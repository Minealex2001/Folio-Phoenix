# Quill (parte de la libreta): fechas, recuerdos y textos sueltos.

# Se añade tras un día: «lunes, 14 de diciembre de 2026 a las 10:30».
quillcore-day-at = { $day } a les { $time }

quillcore-memory-from-chat = d'un xat
quillcore-memory-from-note = de la nota
quillcore-memory-from-meeting = de la reunió
quillcore-memory-manual = afegit a mà
quillcore-memory-from = de
quillcore-memory-origin = { $what } «{ $label }»
quillcore-memory-title = Record { $origin }

# Memoria automática (las instrucciones al modelo están en inglés en crates/quill/src/memory.rs).

quillcore-memory-store-error = No s'ha pogut llegir o desar la memòria

# Quill y la web
quillcore-web-searching = S'està cercant al web «{ $query }»
quillcore-web-reading = S'està llegint { $site }
quillcore-web-reading-page = S'està llegint una web

# El bucle de herramientas
quillcore-agent-no-tools = Aquest model no pot fer canvis; només respon.
quillcore-agent-max-steps = Quill s'ha aturat després de { $count } rondes d'eines sense acabar. Si cal, torna-li-ho a demanar amb més detall.
quillcore-agent-provider-search = la cerca del proveïdor
quillcore-embeddings-unexpected = El model d'embeddings ha retornat una resposta inesperada

# -- Quill Cloud --
quillcore-cloud-in-eu = { $name } (UE)
quillcore-cloud-at-home = { $name } (al teu servidor)
quillcore-cloud-no-ink = No queda tinta
quillcore-cloud-no-today = Per avui no et queden respostes
quillcore-cloud-no-many = Espera que acabin les altres respostes
quillcore-cloud-no-busy = Quill Cloud no pot contestar ara
quillcore-cloud-no-eu = Ningú de la Unió Europea pot contestar ara
quillcore-cloud-no-allow = Falta el teu permís per a qui pot contestar
quillcore-cloud-no-long = La pregunta no hi cap
quillcore-cloud-no-model = Aquesta opció ja no existeix
quillcore-cloud-no-refused = Quill Cloud no ha pogut amb aquesta pregunta
quillcore-cloud-no-cut = La resposta s'ha tallat
quillcore-cloud-signed-out = Entra a Folio Cloud per usar Quill Cloud
quillcore-cloud-offline = No s'ha pogut arribar a Quill Cloud
quillcore-cloud-none = Sense tinta
quillcore-cloud-left = { $n ->
    [one] Queda 1 gota de tinta
   *[other] Queden { $shown } gotes de tinta
}
quillcore-cloud-left-today = { $n ->
    [one] Queda 1 resposta avui
   *[other] Queden { $n } respostes avui
}
quillcore-cloud-more = El { $date } en tindràs { $n } més.
quillcore-cloud-home = Al teu servidor
quillcore-cloud-eu = Unió Europea
quillcore-cloud-out-eu = Fora de la UE
quillcore-cloud-keeps-nothing = no desa res
quillcore-cloud-keeps-some = pot desar-ho un temps
quillcore-cloud-not-sent = La teva pregunta no s'ha enviat.
quillcore-pictures-cost = { $n ->
    [one] 1 gota
   *[other] { $shown } gotes
 } · en queden { $left }
quillcore-pictures-stopping = { $n ->
    [one] Si l'atures, gasta igualment la seva gota.
   *[other] Si l'atures, gasta igualment les seves { $shown } gotes.
 }
quillcore-pictures-drops = { $n ->
    [one] 1 gota
   *[other] { $shown } gotes
 }
quillcore-pictures-no-limit = Sense límit
quillcore-pictures-no-model = Aquesta clau no té cap model que dibuixi.
quillcore-tools-picture = S'està preparant una imatge

# -- Asistente --
quillcore-reach-other = Una altra aplicació
quillcore-reach-nobody = Falta el nom de la persona
quillcore-web-ask = Busco a internet?
quillcore-web-ask-page = Obro aquesta pàgina?
quillcore-web-ask-note = Només hi arriba el que es busca.
quillcore-web-ask-note-city = Només hi arriba el que es busca i la ciutat.
