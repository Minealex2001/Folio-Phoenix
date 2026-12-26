# Almacén (crates/store): lo que escribe en la libreta y errores que ve la persona.

store-first-section = Pàgines
store-default-status-todo = Sense començar
store-default-status-doing = En curs
store-default-status-done = Fet
store-link-embedded-page = Pàgina incrustada

# Lo que la libreta de la app antigua tiene y aún no se importa.
store-left-comments = comentaris de pàgina
store-left-templates = plantilles de pàgina
store-left-ai-chats = converses amb Quill
store-left-integrations = connexions d'integracions (Jira, Slack…)
store-left-history = versions anteriors de l'historial
store-left-profiles = perfils locals

# Copias de seguridad
store-backup-not-a-backup = Aquest fitxer no és una còpia de seguretat de Folio.
store-backup-damaged = La còpia està malmesa o incompleta ({ $detail }). No s'ha restaurat res.
store-backup-too-new = La còpia és d'una versió més recent de Folio (format { $format }). Actualitza Folio per restaurar-la.
store-backup-cancelled = Cancel·lat.
store-backup-d-index-mismatch = l'índex llegit no coincideix amb l'escrit
store-backup-d-not-zip = el fitxer està tallat o no és un ZIP
store-backup-d-index = índex: { $error }
store-backup-d-not-in-index = { $name } no és a l'índex
store-backup-d-missing-files = falten fitxers de l'índex
store-backup-d-checksum = { $name } no coincideix amb la suma de comprovació
store-backup-d-integrity = comprovació d'integritat: { $error }

# Libreta de la app antigua
store-oldvault-wrong-password = La contrasenya no és correcta.
store-oldvault-damaged = La llibreta antiga està malmesa o incompleta: { $detail }
store-oldvault-d-keys = vault.keys té una mida o una versió desconegudes
store-oldvault-d-key-size = clau de dades de mida no vàlida
store-oldvault-d-decrypt = { $name } no es pot desxifrar (fitxer malmès o d'una altra llibreta)
store-oldvault-d-not-object = vault.bin no conté un objecte JSON

# Comunes de importar y exportar
store-cancelled = cancel·lat
store-tally-examples = (p. ex. { $examples })

# Follow-up pass
store-backup-d-unexpected-entry = entrada inesperada { $name }
store-backup-d-no-database = no conté la base de dades
store-backup-d-keys-mismatch = la capçalera de claus no coincideix amb el xifratge
store-backup-d-entry = entrada { $n }: { $error }
store-backup-d-keys-header = capçalera de claus: { $error }
store-oldvault-label = Llibreta { $id }
store-oldvault-d-not-folder = no és una carpeta de llibreta de Folio
store-oldvault-d-no-keys = falta vault.keys
store-oldvault-d-no-tree = falta repo/tree.json
store-oldvault-d-unreadable = { $name } no es pot llegir: { $error }
store-oldvault-d-no-bin = falta vault.bin
