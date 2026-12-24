views-drive-add-files = Add files
views-drive-added-files = { $count ->
        [0] Folder added
        [one] File added
       *[other] { $count } files added
    }
views-drive-adding-n = { $count ->
        [one] Adding file…
       *[other] Adding { $count } files…
    }
views-drive-all-files = All files
views-drive-asc = Ascending
views-drive-clip-empty = The clipboard is empty
views-drive-clip-no-files = The clipboard has no files or images
views-drive-color-blue = Blue
views-drive-color-green = Green
views-drive-color-orange = Orange
views-drive-color-pink = Pink
views-drive-color-red = Red
views-drive-color-teal = Teal
views-drive-color-violet = Violet
views-drive-color-yellow = Yellow
views-drive-contains = { $files ->
        [one] { $files } file
       *[other] { $files } files
    } · { $folders ->
        [one] { $folders } folder
       *[other] { $folders } folders
    }
views-drive-copy-saved = Copy saved: { $name }
views-drive-default = Default
views-drive-del-folders-note = Whatever is in the folders moves to “All files”.
views-drive-del-msg = { $count ->
        [one] The file is removed from this block.
       *[other] The { $count } files are removed from this block.
    }
views-drive-del-n = Delete { $count } items
views-drive-del-title-many = Delete { $count } items?
views-drive-del-title-one = Delete “{ $name }”?
views-drive-del-undo-note = You can undo it right afterwards.
views-drive-delete-ellipsis = Delete…
views-drive-delete-folder = Delete folder
views-drive-deleted-many = { $count } items deleted
views-drive-deleted-one = “{ $name }” deleted
views-drive-desc = Descending
views-drive-drag-items = { $count } items
views-drive-empty-folder = This folder is empty
views-drive-empty-folder-hint = Drag files here, paste them with { $key } or click “Add files”.
views-drive-empty-none = No files yet
views-drive-empty-none-hint = Drag files from your computer, paste them with { $key } or click “Add files”. Folders are just for organizing.
views-drive-empty-search = No file or folder has that name.
views-drive-err-add = Couldn’t add: { $error }
views-drive-err-not-in-notebook = not a file in the notebook
views-drive-err-nothing-save = nothing to save
views-drive-err-open = Couldn’t open the file: it isn’t in the notebook
views-drive-err-paste = Couldn’t paste the image
views-drive-err-read-files = Couldn’t read the notebook’s files.
views-drive-err-save = Couldn’t save the copy
views-drive-folder-color = Folder color
views-drive-folder-color-ellipsis = Folder color…
views-drive-folder-del-note = Its files move to the root.
views-drive-from-notebook = From notebook
views-drive-awaited = “{ $name }” has not reached this device yet
views-drive-gone = “{ $name }” is no longer in the notebook
views-drive-hist-added = added { $names }
views-drive-hist-and-more = { $list } and { $count } more
views-drive-hist-before = Before: { $what }
views-drive-hist-before-empty = Before: empty
views-drive-hist-before-notdrive = Before: text that wasn’t a drive
views-drive-hist-gone-dirs = removed folders { $names }
views-drive-hist-moved = { $count ->
        [one] { $count } moved to another folder
       *[other] { $count } moved to other folders
    }
views-drive-hist-name-quoted = “{ $name }”
views-drive-hist-new-dirs = new folders { $names }
views-drive-hist-removed = removed { $names }
views-drive-hist-renamed = renamed { $names }
views-drive-hist-view-changed = view changed
views-drive-imp-add-n = Add { $count }
views-drive-imp-added = { $count ->
        [one] File added from the notebook
       *[other] { $count } files added from the notebook
    }
views-drive-imp-none = There are no more files in the notebook
views-drive-imp-none-hint = The file, image, audio and video blocks in your pages show up here.
views-drive-imp-pick = Choose files
views-drive-imp-searching = Looking for files in the notebook…
views-drive-imp-select-all = Select all
views-drive-imp-subtitle = Files that are already in your pages, without copying them again. They’re added to “{ $place }”.
views-drive-imp-title = Add from notebook
views-drive-imp-total = { $count ->
        [one] { $count } file
       *[other] { $count } files
    }
views-drive-imp-unselect-all = Deselect all
views-drive-kind-folder = Folder
views-drive-loc-checking = Checking…
views-drive-loc-file = File on this computer: { $path }
views-drive-loc-missing = Missing: it’s no longer in the notebook
views-drive-loc-saved = Saved in the notebook
views-drive-loc-url = Web address: { $url }
views-drive-move-to = Move to…
views-drive-move-to-title = Move to
views-drive-moved-many = { $count } items moved to “{ $place }”
views-drive-moved-one = Moved to “{ $place }”
views-drive-new-folder = New folder
views-drive-no-date = No date
views-drive-no-name = Unnamed
views-drive-no-notebook = No notebook is open
views-drive-no-notebook-save = No notebook is open to save the files in
views-drive-nothing-to-save = There are no files to save
views-drive-open-folder = Open folder
views-drive-open-system = Open with system app
views-drive-origin-notebook = Added from the notebook
views-drive-origin-uploaded = Uploaded
views-drive-originals-deleted = { $msg } · originals deleted from disk
views-drive-pasted = { $count ->
        [one] Image pasted
       *[other] { $count } images pasted
    }
views-drive-pasted-name = Pasted image { $stamp }.{ $ext }
views-drive-pasted-name-n = Pasted image { $stamp } ({ $n }).{ $ext }
views-drive-prop-added = Added
views-drive-prop-contains = Contains
views-drive-prop-folder = Folder
views-drive-prop-inside = Inside
views-drive-prop-location = Location
views-drive-prop-origin = Source
views-drive-prop-size = Size
views-drive-prop-type = Type
views-drive-properties = Properties
views-drive-raw-copied = Text copied
views-drive-raw-copy = Copy the text
views-drive-raw-desc = It isn’t in the format of a file block (it may come from another version or be damaged). It is kept as it is and won’t be changed from here; you can copy it to recover it.
views-drive-raw-empty = (empty)
views-drive-raw-title = This block’s data can’t be read
views-drive-restored = Restored
views-drive-results = { $count ->
        [one] { $count } result for “{ $query }”
       *[other] { $count } results for “{ $query }”
    }
views-drive-row-lacks = Missing
views-drive-row-missing = Not found
views-drive-save-copies = Save copies…
views-drive-save-copy = Save a copy…
views-drive-save-here = Save here
views-drive-save-to-computer = Save to this computer…
views-drive-saved-many = { $count } copies saved in “{ $place }”
views-drive-saved-one = Copy saved in “{ $place }”
views-drive-saved-partial = { $ok } of { $total } copies saved; { $failed } aren’t in the notebook
views-drive-search-ph = Search files…
views-drive-selected = { $count ->
        [one] 1 selected
       *[other] { $count } selected
    }
views-drive-set-delete-originals = Delete the originals after uploading
views-drive-set-delete-originals-desc = When you add files from your computer to a file block (with the button, by dragging them in or pasting them), they are deleted from disk once saved in the notebook. They don’t go through the system trash.
views-drive-set-title = Files (Drive block)
views-drive-sort-added = Date added
views-drive-sort-by = Sort by
views-drive-sort-kind = Type
views-drive-sort-name = Name
views-drive-sort-size = Size
views-drive-sub-both = { $files } files · { $folders } folders
views-drive-sub-empty = Empty
views-drive-sub-files = { $count ->
        [one] { $count } file
       *[other] { $count } files
    }
views-drive-sub-folders = { $count ->
        [one] { $count } folder
       *[other] { $count } folders
    }
views-drive-summary-title = Drive files
views-drive-title = Files
views-drive-type-audio = Audio
views-drive-type-file = File
views-drive-type-image = Image
views-drive-type-video = Video
views-drive-unknown = Unknown
views-drive-view = View
views-drive-viewer-cant = This image can’t be shown
views-drive-viewer-cant-desc = It isn’t in the notebook or its format can’t be drawn.
views-drive-viewer-help-many = ← → to change image · wheel or + − to zoom · Esc to close
views-drive-viewer-help-one = Wheel or + − to zoom · drag to move it · Esc to close
views-drive-viewer-pos = { $n } of { $total }
