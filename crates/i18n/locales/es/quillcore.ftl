# Quill (parte de la libreta): fechas, recuerdos y textos sueltos.

# Se añade tras un día: «lunes, 14 de diciembre de 2026 a las 10:30».
quillcore-day-at = { $day } a las { $time }

quillcore-memory-from-chat = de un chat
quillcore-memory-from-note = de la nota
quillcore-memory-from-meeting = de la reunión
quillcore-memory-manual = añadido a mano
quillcore-memory-from = de
quillcore-memory-origin = { $what } «{ $label }»
quillcore-memory-title = Recuerdo { $origin }

# Memoria automática (las instrucciones al modelo están en inglés en crates/quill/src/memory.rs).

quillcore-memory-store-error = No se pudo leer o guardar la memoria

# Quill y la web
quillcore-web-searching = Buscando en la web «{ $query }»
quillcore-web-reading = Leyendo { $site }
quillcore-web-reading-page = Leyendo una web

# El bucle de herramientas
quillcore-agent-no-tools = Este modelo no puede hacer cambios; solo responde.
quillcore-agent-max-steps = Quill se ha detenido tras { $count } rondas de herramientas sin terminar. Si hace falta, pídeselo de nuevo con más detalle.
quillcore-agent-provider-search = la búsqueda del proveedor
quillcore-embeddings-unexpected = El modelo de embeddings devolvió una respuesta inesperada

# -- Quill Cloud --
quillcore-cloud-in-eu = { $name } (UE)
quillcore-cloud-at-home = { $name } (en tu servidor)
quillcore-cloud-no-ink = No queda tinta
quillcore-cloud-no-today = Por hoy no te quedan respuestas
quillcore-cloud-no-many = Espera a que terminen las otras respuestas
quillcore-cloud-no-busy = Quill Cloud no puede contestar ahora
quillcore-cloud-no-eu = Nadie de la Unión Europea puede contestar ahora
quillcore-cloud-no-allow = Falta tu permiso para quien puede contestar
quillcore-cloud-no-long = La pregunta no cabe
quillcore-cloud-no-model = Esa opción ya no existe
quillcore-cloud-no-refused = Quill Cloud no pudo con esta pregunta
quillcore-cloud-no-cut = La respuesta se cortó
quillcore-cloud-signed-out = Entra en Folio Cloud para usar Quill Cloud
quillcore-cloud-offline = No se pudo llegar a Quill Cloud
quillcore-cloud-none = Sin tinta
quillcore-cloud-left = { $n ->
    [one] Queda 1 gota de tinta
   *[other] Quedan { $shown } gotas de tinta
}
quillcore-cloud-left-today = { $n ->
    [one] Queda 1 respuesta hoy
   *[other] Quedan { $n } respuestas hoy
}
quillcore-cloud-more = El { $date } tendrás { $n } más.
quillcore-cloud-home = En tu servidor
quillcore-cloud-eu = Unión Europea
quillcore-cloud-out-eu = Fuera de la UE
quillcore-cloud-keeps-nothing = no guarda nada
quillcore-cloud-keeps-some = puede guardarlo un tiempo
quillcore-cloud-not-sent = Tu pregunta no se ha enviado.
quillcore-pictures-cost = { $n ->
    [one] 1 gota
   *[other] { $shown } gotas
 } · quedan { $left }
quillcore-pictures-stopping = { $n ->
    [one] Si la paras, gasta igual su gota.
   *[other] Si la paras, gasta igual sus { $shown } gotas.
 }
quillcore-pictures-drops = { $n ->
    [one] 1 gota
   *[other] { $shown } gotas
 }
quillcore-pictures-no-limit = Sin límite
quillcore-pictures-no-model = Esta clave no tiene ningún modelo que dibuje.
quillcore-tools-picture = Preparando una imagen

# -- Asistente --
quillcore-reach-other = Otra aplicación
quillcore-reach-nobody = Falta el nombre de la persona
quillcore-web-ask = ¿Busco en internet?
quillcore-web-ask-page = ¿Abro esta página?
quillcore-web-ask-note = Solo le llega lo que se busca.
quillcore-web-ask-note-city = Solo le llega lo que se busca y la ciudad.
