# Almacén (crates/store): lo que escribe en la libreta y errores que ve la persona.

store-first-section = Páxinas
store-default-status-todo = Sen comezar
store-default-status-doing = En curso
store-default-status-done = Feito
store-link-embedded-page = Páxina incrustada

# Lo que la libreta de la app antigua tiene y aún no se importa.
store-left-comments = comentarios de páxina
store-left-templates = modelos de páxina
store-left-ai-chats = conversas con Quill
store-left-integrations = conexións de integracións (Jira, Slack…)
store-left-history = versións anteriores do historial
store-left-profiles = perfís locais

# Copias de seguridad
store-backup-not-a-backup = Este ficheiro non é unha copia de seguranza de Folio.
store-backup-damaged = A copia está danada ou incompleta ({ $detail }). Non se restaurou nada.
store-backup-too-new = A copia é dunha versión máis recente de Folio (formato { $format }). Actualiza Folio para restaurala.
store-backup-cancelled = Cancelado.
store-backup-d-index-mismatch = o índice lido non coincide co escrito
store-backup-d-not-zip = o ficheiro está cortado ou non é un ZIP
store-backup-d-index = índice: { $error }
store-backup-d-not-in-index = { $name } non está no índice
store-backup-d-missing-files = faltan ficheiros do índice
store-backup-d-checksum = { $name } non coincide coa súa suma de comprobación
store-backup-d-integrity = comprobación de integridade: { $error }

# Libreta de la app antigua
store-oldvault-wrong-password = O contrasinal non é correcto.
store-oldvault-damaged = A libreta antiga está danada ou incompleta: { $detail }
store-oldvault-d-keys = vault.keys ten un tamaño ou unha versión descoñecidos
store-oldvault-d-key-size = clave de datos de tamaño non válido
store-oldvault-d-decrypt = { $name } non se pode descifrar (ficheiro danado ou doutra libreta)
store-oldvault-d-not-object = vault.bin non contén un obxecto JSON

# Comunes de importar y exportar
store-cancelled = cancelado
store-tally-examples = (p. ex. { $examples })

# Follow-up pass
store-backup-d-unexpected-entry = entrada inesperada { $name }
store-backup-d-no-database = non contén a base de datos
store-backup-d-keys-mismatch = a cabeceira de claves non coincide co cifrado
store-backup-d-entry = entrada { $n }: { $error }
store-backup-d-keys-header = cabeceira de claves: { $error }
store-oldvault-label = Libreta { $id }
store-oldvault-d-not-folder = non é un cartafol de libreta de Folio
store-oldvault-d-no-keys = falta vault.keys
store-oldvault-d-no-tree = falta repo/tree.json
store-oldvault-d-unreadable = { $name } non se pode ler: { $error }
store-oldvault-d-no-bin = falta vault.bin
