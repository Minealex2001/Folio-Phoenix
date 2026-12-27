# Almacén (crates/store): lo que escribe en la libreta y errores que ve la persona.

store-first-section = Orriak
store-default-status-todo = Hasi gabe
store-default-status-doing = Abian
store-default-status-done = Eginda
store-link-embedded-page = Txertatutako orria

# Lo que la libreta de la app antigua tiene y aún no se importa.
store-left-comments = orriko iruzkinak
store-left-templates = orri-txantiloiak
store-left-ai-chats = Quillekin izandako elkarrizketak
store-left-integrations = integrazioen konexioak (Jira, Slack…)
store-left-history = historiaren aurreko bertsioak
store-left-profiles = profil lokalak

# Copias de seguridad
store-backup-not-a-backup = Fitxategi hau ez da Folio-babeskopia bat.
store-backup-damaged = Kopia hondatuta edo osatu gabe dago ({ $detail }). Ez da ezer leheneratu.
store-backup-too-new = Kopia Folioren bertsio berriago batekoa da ({ $format } formatua). Eguneratu Folio leheneratzeko.
store-backup-cancelled = Utzita.
store-backup-d-index-mismatch = irakurritako indizea ez dator bat idatzitakoarekin
store-backup-d-not-zip = fitxategia moztuta dago edo ez da ZIP bat
store-backup-d-index = indizea: { $error }
store-backup-d-not-in-index = { $name } ez dago indizean
store-backup-d-missing-files = indizeko fitxategiak falta dira
store-backup-d-checksum = { $name } ez dator bat bere kontrol-batuketarekin
store-backup-d-integrity = osotasun-egiaztapena: { $error }

# Libreta de la app antigua
store-oldvault-wrong-password = Pasahitza ez da zuzena.
store-oldvault-damaged = Koaderno zaharra hondatuta edo osatu gabe dago: { $detail }
store-oldvault-d-keys = vault.keys fitxategiak tamaina edo bertsio ezezaguna du
store-oldvault-d-key-size = tamaina baliogabeko datu-gakoa
store-oldvault-d-decrypt = ezin da { $name } desenkriptatu (fitxategi hondatua edo beste koaderno batekoa)
store-oldvault-d-not-object = vault.bin fitxategiak ez du JSON objekturik

# Comunes de importar y exportar
store-cancelled = utzita
store-tally-examples = (adib. { $examples })

# Follow-up pass
store-backup-d-unexpected-entry = ustekabeko sarrera: { $name }
store-backup-d-no-database = ez du datu-baserik
store-backup-d-keys-mismatch = gakoen goiburua ez dator bat enkriptazioarekin
store-backup-d-entry = { $n }. sarrera: { $error }
store-backup-d-keys-header = gakoen goiburua: { $error }
store-oldvault-label = Koadernoa { $id }
store-oldvault-d-not-folder = ez da Folio-koaderno baten karpeta
store-oldvault-d-no-keys = vault.keys falta da
store-oldvault-d-no-tree = repo/tree.json falta da
store-oldvault-d-unreadable = { $name } ez da irakurgarria: { $error }
store-oldvault-d-no-bin = vault.bin falta da
