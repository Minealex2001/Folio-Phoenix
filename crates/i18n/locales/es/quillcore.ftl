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
