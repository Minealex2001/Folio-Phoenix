# Almacén (crates/store): lo que escribe en la libreta y errores que ve la persona.

store-first-section = Páginas
store-default-status-todo = Não iniciado
store-default-status-doing = Em andamento
store-default-status-done = Concluído
store-link-embedded-page = Página incorporada

# Lo que la libreta de la app antigua tiene y aún no se importa.
store-left-comments = comentários de página
store-left-templates = modelos de página
store-left-ai-chats = conversas com Quill
store-left-integrations = conexões de integrações (Jira, Slack…)
store-left-history = versões anteriores do histórico
store-left-profiles = perfis locais

# Copias de seguridad
store-backup-not-a-backup = Este arquivo não é um backup do Folio.
store-backup-damaged = O backup está corrompido ou incompleto ({ $detail }). Nada foi restaurado.
store-backup-too-new = O backup é de uma versão mais recente do Folio (formato { $format }). Atualize o Folio para restaurá-lo.
store-backup-cancelled = Cancelado.
store-backup-d-index-mismatch = o índice lido não coincide com o gravado
store-backup-d-not-zip = o arquivo está cortado ou não é um ZIP
store-backup-d-index = índice: { $error }
store-backup-d-not-in-index = { $name } não está no índice
store-backup-d-missing-files = faltam arquivos do índice
store-backup-d-checksum = { $name } não coincide com a soma de verificação
store-backup-d-integrity = verificação de integridade: { $error }

# Libreta de la app antigua
store-oldvault-wrong-password = A senha não está correta.
store-oldvault-damaged = O caderno antigo está corrompido ou incompleto: { $detail }
store-oldvault-d-keys = vault.keys tem um tamanho ou uma versão desconhecidos
store-oldvault-d-key-size = chave de dados de tamanho inválido
store-oldvault-d-decrypt = não é possível descriptografar { $name } (arquivo corrompido ou de outro caderno)
store-oldvault-d-not-object = vault.bin não contém um objeto JSON

# Comunes de importar y exportar
store-cancelled = cancelado
store-tally-examples = (p. ex. { $examples })

# Follow-up pass
store-backup-d-unexpected-entry = entrada inesperada { $name }
store-backup-d-no-database = não contém o banco de dados
store-backup-d-keys-mismatch = o cabeçalho de chaves não coincide com a criptografia
store-backup-d-entry = entrada { $n }: { $error }
store-backup-d-keys-header = cabeçalho de chaves: { $error }
store-oldvault-label = Caderno { $id }
store-oldvault-d-not-folder = não é uma pasta de caderno do Folio
store-oldvault-d-no-keys = falta vault.keys
store-oldvault-d-no-tree = falta repo/tree.json
store-oldvault-d-unreadable = { $name } não pode ser lido: { $error }
store-oldvault-d-no-bin = falta vault.bin
