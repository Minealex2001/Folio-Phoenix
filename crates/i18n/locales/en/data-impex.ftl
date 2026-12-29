# Import and export: dialogs, progress and summaries.

data-impex-n-pages = { $count ->
        [one] { $count } page
       *[other] { $count } pages
    }
data-impex-n-blocks = { $count ->
        [one] { $count } block
       *[other] { $count } blocks
    }
data-impex-n-attachments = { $count ->
        [one] { $count } attachment
       *[other] { $count } attachments
    }
data-impex-n-databases = { $count ->
        [one] { $count } database
       *[other] { $count } databases
    }
data-impex-n-canvases = { $count ->
        [one] { $count } canvas (.canvas), each on its own page.
       *[other] { $count } canvases (.canvas), each on its own page.
    }
data-impex-n-evernote = { $count ->
        [one] Read from Evernote: { $count } note.
       *[other] Read from Evernote: { $count } notes.
    }
data-impex-n-keep = { $count ->
        [one] Read from Google Keep: { $count } note.
       *[other] Read from Google Keep: { $count } notes.
    }
data-impex-n-trello = { $count ->
        [one] Read from Trello: { $count } board.
       *[other] Read from Trello: { $count } boards.
    }
data-impex-n-sections = { $count ->
        [one] { $count } new section.
       *[other] { $count } new sections.
    }
data-impex-n-pages-bare = { $count ->
        [one] { $count } page
       *[other] { $count } pages
    }
data-impex-spoken-list = { $rest }, or { $last }
data-impex-under-tenth = under 0.1 s
data-impex-old-pw-placeholder = Previous Folio password
data-impex-export-here = Export here
data-impex-export-failed = Couldn't export
data-impex-size-in-time = { $size } in { $time }
data-impex-export-approx = What was exported approximately:
data-impex-export-cancelled = Export cancelled
data-impex-saved-to = Saved to { $path }
data-impex-export-skipped = What couldn't be exported:
data-impex-export-done = Export finished
data-impex-no-half-file = No half-written file was left behind.
data-impex-what-you-chose = What you chose
data-impex-is-notebook = { $name } is a whole notebook (or contains one). Notebooks are imported as a new notebook; this one is left untouched.
data-impex-only-loose = Only loose pages are added here: Markdown (.md), text (.txt), web page (.html) or table (.csv) files.
data-impex-default-name = files
data-impex-wrapper-title = Imported · { $name }
data-impex-writer-stopped = the writing process has stopped
data-impex-no-notebook-made = No notebook was created.
data-impex-is-obsidian = Recognized as an Obsidian vault.
data-impex-import-approx = What was imported approximately:
data-impex-per-teamspace = In new notebooks, one per teamspace (“{ $name }”), unencrypted: you can encrypt them in Settings.
data-impex-new-notebook-plain = In the new notebook “{ $name }”, unencrypted.
data-impex-import-done = Import finished
data-impex-import-cancelled = Import cancelled
data-impex-no-page-made = No page was created.
data-impex-import-skipped = What wasn't imported:
data-impex-import-failed = Couldn't import
data-impex-search-here = Look here
data-impex-stage-checking-pw = Checking the password
data-impex-stage-prep-encrypt = Preparing encryption for the new notebook
data-impex-stage-reading = Decrypting and reading the notebook
data-impex-stage-pages = Copying pages
data-impex-stage-attachments = Copying attachments
data-impex-old-wrong-pw = The password isn't correct. It's the one you used to open this notebook in the previous Folio.
data-impex-old-kept = The previous Folio notebook is still where it was, unchanged.
data-impex-old-new-encrypted = In the new notebook “{ $name }”, encrypted with the same password.
data-impex-old-dup-ids = { $count ->
        [one] { $count } block with an empty or duplicate ID got a new one
       *[other] { $count } blocks with an empty or duplicate ID got a new one
    }
data-impex-old-tree-unreadable = the page order couldn't be read: pages follow creation order
data-impex-old-pages-failed = { $count ->
        [one] { $count } damaged page arrived empty
       *[other] { $count } damaged pages arrived empty
    }
data-impex-old-att-missing = { $count ->
        [one] { $count } attachment referenced in blocks that was not in the folder
       *[other] { $count } attachments referenced in blocks that were not in the folder
    }
data-impex-old-att-failed = { $count ->
        [one] { $count } attachment that could not be read
       *[other] { $count } attachments that could not be read
    }
data-impex-old-done = Notebook imported
data-impex-stage-preparing = Preparing
data-impex-old-brought = Brought over: pages and subpages in order, blocks, tasks, the Trash and attachments.
data-impex-old-no-folder = The previous Folio folder wasn't found on this computer. If it's somewhere else, choose it with “Other folder…”.
data-impex-old-none = There are no previous Folio notebooks in this folder.
data-impex-old-encrypted = Encrypted
data-impex-old-changed = modified { $month }/{ $day }/{ $year }
data-impex-old-format = old format
data-impex-searched-in = Searched in { $path }
data-impex-old-type-pw = Type the password you used to open this notebook in the previous Folio.
data-impex-old-checking = Checking the password… (it can take a few seconds)
data-impex-old-encrypt-new = Encrypt the new notebook with this same password
data-impex-old-not-encrypted = This notebook wasn't encrypted: no password needed. The new notebook will be unencrypted (you can encrypt it later in Settings).
data-impex-old-will-bring = Brought over: pages and subpages in order, blocks, tasks, the Trash and attachments.
data-impex-old-wont-bring = Not brought over yet: comments, templates, Quill conversations, integration connections or version history.
data-impex-old-untouched = The previous Folio notebook is not modified: it stays where it is.
data-impex-scope-page = This page
data-impex-scope-tree = This page and its subpages
data-impex-scope-all = The whole notebook
data-impex-what-export = What to export
data-impex-format = Format
data-impex-old-plain = Unencrypted
data-impex-old-encrypt-new-detail = Recommended. If you turn it off, the new notebook will be unencrypted on this computer.
data-impex-scope-page-detail = “{ $title }”, without its subpages.
data-impex-scope-tree-detail = A folder that reproduces the page tree.
data-impex-scope-all-detail = All the pages of “{ $name }”.
data-impex-zip = Compress into a ZIP file
data-impex-export-pw = Notebook password
data-impex-warn-encrypted = This notebook is encrypted, but the export will NOT be: anyone who has the files will be able to read them.
data-impex-warn-plain = The export is not encrypted: anyone who has the files will be able to read them.
data-impex-prev-folio = Previous Folio
data-impex-loose-pages = Loose pages
data-impex-note-pages = To bring in a whole notebook (OneNote, Evernote, Notion, Obsidian, the previous Folio…) a new notebook is created: use “Import a notebook”. Nothing is overwritten. Nothing is downloaded from the internet.
data-impex-cancelling = Cancelling…
data-impex-preparing = Preparing…
data-impex-loose-pages-detail = Markdown (.md), text (.txt), web page (.html) or table (.csv) files. Each file becomes a page in this notebook.
data-impex-cancel-note-old = You can cancel: nothing will be left half-done. The previous Folio notebook is not modified.
data-impex-cancel-note = You can cancel: nothing will be left half-done.
data-impex-ts-sections-new = Each teamspace as a section of the new notebook
data-impex-ts-own = Each teamspace in its own notebook
data-impex-section-new = A new notebook, “{ $title }”, will be created with the pages of this section and everything inside them: blocks, attachments and properties.
data-impex-section-warn-enc = The new notebook is created unencrypted: you can encrypt it later in Settings. If something fails or you cancel, this notebook stays as it was.
data-impex-section-warn-plain = The new notebook is created unencrypted (you can encrypt it in Settings). If something fails or you cancel, this notebook stays as it was.
data-impex-process-stopped = the process has stopped
data-impex-section-kept = This notebook stays as it was; no notebook was created.
data-impex-section-trashed = The section is in this notebook's Trash (30 days).
data-impex-section-trash-failed = The new notebook is ready, but the section couldn't be moved to the Trash and is still here: { $error }
data-impex-section-done = Section moved to a new notebook
data-impex-cancelled = Cancelled
data-impex-exporting = Exporting…
data-impex-pick-notebook = Choose the notebook you want to bring over.
data-impex-unlock-title = Unlock “{ $name }”
data-impex-notion-title = Import from Notion
data-impex-moving = Moving to a new notebook…
data-impex-export-title = Export
data-impex-is-nb-title = This is a notebook
data-impex-pages-title = Import pages
data-impex-import-title-plain = Import
data-impex-export-btn = Export…
data-impex-create-notebook = Create a new notebook
data-impex-import-notebook = Import a notebook…
data-impex-pick-files = Choose files…
data-impex-pick-folder = Choose folder…
data-impex-other-folder = Other folder…
data-impex-checking = Checking…
data-impex-open-notebook = Open notebook
data-impex-importing = Importing…
data-impex-old-to-new = From the previous Folio to a new notebook.
data-impex-import-title = Import “{ $name }”
data-impex-notion-sub = { $count ->
        [one] The export contains { $count } teamspace. Choose which to import and where.
       *[other] The export contains { $count } teamspaces. Choose which to import and where.
    }
data-impex-move = Move to a new notebook
data-impex-export-sub = { $formats }, on your computer.
data-impex-pages-sub = Adds loose pages to “{ $name }”.
data-impex-ts-sections-detail = The usual choice: all together, Quill sees everything.
data-impex-ts-sections-here = Each teamspace as a section of this notebook
data-impex-ts-own-detail = Separate: each has its own password, lock and Quill memory. They are created unencrypted.
data-impex-section-trash = When it is ready, the section will go to this notebook's Trash, where it can be recovered for 30 days.
data-impex-section-failed = Couldn't move the section
data-impex-section-default = Section
data-impex-zip-detail = A single file, handy to store or send.
data-impex-old-readonly = Folio only reads these notebooks: they stay where they are, unchanged. What you choose is copied to a new notebook.
data-impex-wait = Wait until the import or export finishes.
data-impex-from-title = Where are you coming from?
data-impex-from-sub = What you bring goes to a new notebook.
data-impex-from-old = Encrypted notebooks too
data-impex-from-notion = Connect, or a ZIP
data-impex-from-notion-web = The ZIP it exports
data-impex-from-onenote = .one, .onepkg or ZIP
data-impex-from-obsidian = The vault folder
data-impex-from-others = Others
data-impex-from-files = Files
data-impex-from-files-detail = Markdown, HTML, text, CSV
data-impex-from-folder = A folder
data-impex-from-folder-detail = With its subfolders
data-impex-from-backup = Folio backup
data-impex-from-offline = Nothing is downloaded from the internet.
data-impex-notion-zip-title = Notion ZIP
data-impex-notion-step-1 = In Notion, open Settings › General › “Export all workspace content”.
data-impex-notion-step-3 = Notion emails you a link. Download the ZIP and choose it here.
data-impex-onenote-step-1 = In the browser, open OneNote for the web and your notebooks.
data-impex-onenote-step-2 = Right-click one › “Export notebook”.
data-impex-onenote-step-3 = Choose the ZIP here. .one and .onepkg work too.
data-impex-onenote-note = OneNote only offers this for personal OneDrive accounts.
data-impex-evernote-step-1 = In Evernote for desktop, open the list of notebooks.
data-impex-evernote-step-2 = “…” menu of a notebook › “Export notebook…” › ENEX.
data-impex-evernote-step-3 = Choose the file here. You can choose several.
data-impex-from-word = .docx, also from Google Docs
data-impex-from-keep = The Google Takeout download
data-impex-from-trello = Exported boards (.json)
data-impex-word-step-1 = From Word, the document as it is (.docx). Save an old .doc as .docx first.
data-impex-word-step-2 = From Google Docs: File › Download › Microsoft Word (.docx).
data-impex-word-step-3 = Choose the documents here, or a ZIP with several.
data-impex-keep-step-1 = At takeout.google.com, leave only Keep ticked and press “Next step”.
data-impex-keep-step-2 = Create the export. Google emails you when it is ready: download the ZIP.
data-impex-keep-step-3 = Choose it here, without unzipping it.
data-impex-trello-step-1 = In Trello, open the board and its “…” menu.
data-impex-trello-step-2 = “Print, Export, and Share” › export as JSON. Save the file.
data-impex-trello-step-3 = Choose it here: several at once, or the ZIP of a whole Workspace.
data-impex-obsidian-step-1 = The vault is a folder on your computer: the one with “.obsidian” inside.
data-impex-obsidian-step-2 = Choose it here.
data-impex-notion-how = How shall we bring it?
data-impex-notion-connect = Connect to Notion
data-impex-notion-connect-detail = With each column's type, the views and the comments. Uses the internet.
data-impex-notion-more = Brings more
data-impex-notion-zip = An exported ZIP
data-impex-notion-zip-detail = No internet. Keeps the teamspaces.
data-impex-note-new = A new notebook will be created with what you import, unencrypted (you can encrypt it later in Settings). Nothing is downloaded from the internet.
data-impex-is-notion = Recognized as a Notion export.
data-impex-notion-step-2 = “HTML” format, which brings more than “Markdown & CSV” (that works too). If you see “Include private pages”, turn it on.
data-impex-notion-reads = Folio only reads: it changes nothing there.
data-impex-notion-token-1 = Open Notion’s tokens page.
data-impex-notion-token-2 = Press “New token”, give it a name and choose 7 days.
data-impex-notion-token-3 = “Create token”, copy it and paste it here.
data-impex-notion-open = Open Notion
data-impex-notion-paste = Paste the token
data-impex-notion-refused = Notion does not accept it. Copy all of it or create another.
data-impex-notion-expired = Notion no longer accepts the token. Create another to go on.
data-impex-notion-offline = Cannot reach Notion.
data-impex-notion-disk = Could not save to disk: { $error }
data-impex-notion-said = Notion answered with an error ({ $error }).
data-impex-notion-nothing = That token does not reach any page.
data-impex-notion-listing = { $count ->
        [one] { $count } page found…
       *[other] { $count } pages found…
    }
data-impex-notion-keyring = It is kept in this computer’s keychain and deleted at the end.
data-impex-notion-memory = This computer has no keychain: the token is forgotten when Folio closes.
data-impex-notion-owner = On the free and Business plans, by default only the owner of the workspace can create it.
data-impex-notion-half = It was left halfway. With the token, it goes on from there.
data-impex-notion-discard = Discard what came
data-impex-notion-pick = What do you want to bring?
data-impex-notion-pick-sub = The top-level pages, with everything inside.
data-impex-notion-each = Each one comes as a
data-impex-notion-as-section = Section
data-impex-notion-as-page = Page
data-impex-notion-new = new notebook
data-impex-notion-bring = Bring
data-impex-notion-bringing = Bringing from Notion
data-impex-notion-meanwhile = You can close this and carry on.
data-impex-notion-making = Making the notebook…
data-impex-notion-of = { $done } of { $total } pages
data-impex-notion-left = { $count ->
        [one] about { $count } min left
       *[other] about { $count } min left
    }
data-impex-notion-waiting = Offline: it goes on when it is back.
data-impex-notion-stopping = Stopping…
data-impex-notion-stop = Stop
data-impex-notion-behind = Go on in the background
data-impex-notion-halted = The import from Notion was left halfway
data-impex-notion-ready = { $count ->
        [one] Notion: { $count } page in a new notebook
       *[other] Notion: { $count } pages in a new notebook
    }
data-impex-notion-see = See
data-impex-notion-not-forgotten = The token could not be deleted from the keychain: remove it in Notion.
data-impex-notion-revoke = Remove it in Notion
data-impex-here = It is here
data-impex-here-of = Your { $app } is here
data-impex-word-pages = { $count ->
        [one] page
       *[other] pages
    }
data-impex-word-databases = { $count ->
        [one] database
       *[other] databases
    }
data-impex-word-files = { $count ->
        [one] file
       *[other] files
    }
data-impex-changed = { $count ->
        [one] One thing changed a little
       *[other] { $count } things changed a little
    }
data-impex-left-out = { $count ->
        [one] One thing was left out
       *[other] { $count } things were left out
    }
data-impex-notion-cut = It was left halfway
data-impex-notion-go-on = Go on
data-impex-notion-halted-kept = What came is kept.
data-impex-notion-forgotten = Token deleted from this computer
data-impex-of-pages = of { $total } pages
data-impex-of = of { $total }
