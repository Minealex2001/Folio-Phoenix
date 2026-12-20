# Almacén (crates/store): lo que escribe en la libreta y errores que ve la persona.

store-first-section = Páginas
store-default-status-todo = Sin empezar
store-default-status-doing = En curso
store-default-status-done = Hecho
store-link-embedded-page = Página incrustada

# Lo que la libreta de la app antigua tiene y aún no se importa.
store-left-comments = comentarios de página
store-left-templates = plantillas de página
store-left-ai-chats = conversaciones con Quill
store-left-integrations = conexiones de integraciones (Jira, Slack…)
store-left-history = versiones anteriores del historial
store-left-profiles = perfiles locales

# Copias de seguridad
store-backup-not-a-backup = Este archivo no es una copia de seguridad de Folio.
store-backup-damaged = La copia está dañada o incompleta ({ $detail }). No se ha restaurado nada.
store-backup-too-new = La copia es de una versión más reciente de Folio (formato { $format }). Actualiza Folio para restaurarla.
store-backup-cancelled = Cancelado.
store-backup-d-index-mismatch = el índice leído no coincide con el escrito
store-backup-d-not-zip = el archivo está cortado o no es un ZIP
store-backup-d-index = índice: { $error }
store-backup-d-not-in-index = { $name } no está en el índice
store-backup-d-missing-files = faltan archivos del índice
store-backup-d-checksum = { $name } no coincide con su suma de comprobación
store-backup-d-integrity = comprobación de integridad: { $error }

# Libreta de la app antigua
store-oldvault-wrong-password = La contraseña no es correcta.
store-oldvault-damaged = La libreta antigua está dañada o incompleta: { $detail }
store-oldvault-d-keys = vault.keys tiene un tamaño o una versión desconocidos
store-oldvault-d-key-size = clave de datos de tamaño inválido
store-oldvault-d-decrypt = { $name } no se puede descifrar (archivo dañado o de otra libreta)
store-oldvault-d-not-object = vault.bin no contiene un objeto JSON

# Comunes de importar y exportar
store-cancelled = cancelado
store-tally-examples = (p. ej. { $examples })

# Follow-up pass
store-backup-d-unexpected-entry = entrada inesperada { $name }
store-backup-d-no-database = no contiene la base de datos
store-backup-d-keys-mismatch = la cabecera de claves no coincide con el cifrado
store-backup-d-entry = entrada { $n }: { $error }
store-backup-d-keys-header = cabecera de claves: { $error }
store-oldvault-label = Libreta { $id }
store-oldvault-d-not-folder = no es una carpeta de libreta de Folio
store-oldvault-d-no-keys = falta vault.keys
store-oldvault-d-no-tree = falta repo/tree.json
store-oldvault-d-unreadable = { $name } no es legible: { $error }
store-oldvault-d-no-bin = falta vault.bin
