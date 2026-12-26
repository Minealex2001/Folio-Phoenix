# Export (crates/interop): fixed export texts and notes.

store-export-note-canvas-shapes = Canvases as .canvas: Folio shapes and blocks become text cards (the page keeps the whole canvas)
store-export-note-canvas-strokes = Canvases as .canvas: freehand strokes don’t fit in JSON Canvas (the page keeps the whole canvas)
store-export-note-missing-attachments = Attachments missing from the notebook (the address is kept)
store-export-note-big-images = Images over 40 MiB not embedded
store-export-note-unreadable-attachments = Attachments that couldn’t be read
store-export-err-page-missing = the page doesn’t exist or is in the Trash
store-export-stage-pages = Exporting pages
store-export-stage-attachments = Copying attachments
store-export-kind-task-md = Tasks: date, priority and status as text and in a folio comment
store-export-kind-kanban-md = Kanban boards: settings in a folio comment (the cards are the tasks)
store-export-kind-meeting-md = Meetings: readable transcript + full data in a folio comment
store-export-kind-database-md = Databases: readable table of the active view + full data in a folio comment
store-export-kind-database-other = Databases: table of the active view (no filters; formulas and rollups calculated)
store-export-kind-canvas-md = Canvases: a .canvas file next to the page (JSON Canvas, opens in Obsidian) and full data in a folio comment
store-export-kind-toggle-md = Toggles written as lists
store-export-kind-callout-md = Callouts written as “> [!NOTE]”
store-export-kind-kanban-other = Kanban boards shown as a note (the cards appear as tasks)
store-export-kind-meeting-other = Meetings: summary and transcript as text (no audio)
store-export-kind-media-pdf = Audio and video: only the file name (copied to attachments/)
store-export-kind-files-text = Pictures and files: only their name
store-export-kind-toc-omitted = Tables of contents and breadcrumbs omitted
store-export-task-due = due { $date }
store-export-task-priority = { $level ->
        [low] low
        [medium] medium
        [high] high
        [urgent] urgent
       *[other] { $other }
    } priority
store-export-task-in-progress = in progress
store-export-task-untitled = Untitled task
store-export-image-link = Image: { $address }
store-export-image-missing = Image unavailable: { $address }
store-export-drive-empty = Drive files: empty
store-export-drive-title = Drive files
store-export-template-button = template button
store-export-kanban-note = Kanban board: its cards are this page’s tasks.
store-export-meeting = Meeting
store-export-meeting-titled = Meeting: { $title }
store-export-database = Database
store-export-kanban-md = Kanban board: the cards are this page’s tasks.
store-export-toc = Table of contents
store-export-breadcrumb = Page breadcrumb
store-export-block = Block “{ $kind }”
store-export-embed-missing = Embedded page that doesn’t exist: { $name }
store-export-embed-outside = Embedded page that isn’t in this export
store-export-column = Column { $index } of { $total }
store-export-pdf-font = couldn’t read a font
store-export-pdf-failed = couldn’t generate the PDF
store-export-file = File: { $name }
store-export-empty = Empty
store-export-drive-unreadable = (block data not readable)
store-export-canvas-summary = Canvas: { $summary }
store-export-canvas-unreadable = Canvas (can’t be read)
store-export-template-label = Template
store-export-template-text = Template text…
store-export-no-name = Unnamed

# Follow-up pass
store-export-err-create = could not create { $path }
store-export-notebook-name = Notebook
store-export-err-canvas-svg = canvas SVG
store-export-note-pdf-glyphs = PDF: characters with no glyph in the fonts (emoji, CJK) were omitted
