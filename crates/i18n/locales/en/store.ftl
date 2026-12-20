# Store (crates/store): what it writes into the notebook and errors the person sees.

store-first-section = Pages
store-default-status-todo = Not started
store-default-status-doing = In progress
store-default-status-done = Done
store-link-embedded-page = Embedded page

# What the old app's notebook holds that isn't imported yet.
store-left-comments = page comments
store-left-templates = page templates
store-left-ai-chats = conversations with Quill
store-left-integrations = integration connections (Jira, Slack…)
store-left-history = earlier history versions
store-left-profiles = local profiles

# Backups
store-backup-not-a-backup = This file isn’t a Folio backup.
store-backup-damaged = The backup is damaged or incomplete ({ $detail }). Nothing was restored.
store-backup-too-new = The backup comes from a newer version of Folio (format { $format }). Update Folio to restore it.
store-backup-cancelled = Cancelled.
store-backup-d-index-mismatch = the index read doesn’t match the one written
store-backup-d-not-zip = the file is cut off or isn’t a ZIP
store-backup-d-index = index: { $error }
store-backup-d-not-in-index = { $name } isn’t in the index
store-backup-d-missing-files = files from the index are missing
store-backup-d-checksum = { $name } doesn’t match its checksum
store-backup-d-integrity = integrity check: { $error }

# Old app's notebook
store-oldvault-wrong-password = The password isn’t correct.
store-oldvault-damaged = The old notebook is damaged or incomplete: { $detail }
store-oldvault-d-keys = vault.keys has an unknown size or version
store-oldvault-d-key-size = data key has an invalid size
store-oldvault-d-decrypt = { $name } can’t be decrypted (damaged file or from another notebook)
store-oldvault-d-not-object = vault.bin doesn’t contain a JSON object

# Shared by import and export
store-cancelled = cancelled
store-tally-examples = (e.g. { $examples })

# Follow-up pass
store-backup-d-unexpected-entry = unexpected entry { $name }
store-backup-d-no-database = does not contain the database
store-backup-d-keys-mismatch = the key header does not match the encryption
store-backup-d-entry = entry { $n }: { $error }
store-backup-d-keys-header = key header: { $error }
store-oldvault-label = Notebook { $id }
store-oldvault-d-not-folder = not a Folio notebook folder
store-oldvault-d-no-keys = vault.keys is missing
store-oldvault-d-no-tree = repo/tree.json is missing
store-oldvault-d-unreadable = { $name } is not readable: { $error }
store-oldvault-d-no-bin = vault.bin is missing
