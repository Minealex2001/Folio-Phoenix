# Notebooks: Trash, move, maintenance, file association.

data-notebooks-assoc-type = { $app } backup
data-notebooks-assoc-comment = Notes, tasks, calendar and meetings
data-notebooks-maint-snapshot = Could not save a version
data-notebooks-maint-prune = Could not prune old versions
data-notebooks-maint-trash = Could not empty the old Trash
data-notebooks-maint-gc = Could not free unused files
data-notebooks-move-search = Search for a page or folder
data-notebooks-move-root = Notebook root
data-notebooks-move-current = Current location
data-notebooks-move-none = No page or folder has that name.
data-notebooks-move-here = Move here
data-notebooks-move-title = Move “{ $title }”
data-notebooks-move-sub = Choose where to put it: it goes to the end of that page or folder.
data-notebooks-trash-never = never expires
data-notebooks-trash-restored-in = “{ $title }” restored in “{ $parent }”
data-notebooks-trash-search = Search the Trash
data-notebooks-trash-restore-failed = Couldn't restore: { $error }
data-notebooks-trash-restore-timeout = Couldn't restore: timed out
data-notebooks-trash-deleted = “{ $title }” was deleted forever
data-notebooks-trash-delete-failed = Couldn't delete: { $error }
data-notebooks-trash-delete-timeout = Couldn't delete: timed out
data-notebooks-trash-empty-failed = Couldn't empty the Trash: { $error }
data-notebooks-trash-empty-timeout = Couldn't empty the Trash: timed out
data-notebooks-trash-moved = Moved { $when }
data-notebooks-trash-returns-to = will return to “{ $parent }”
data-notebooks-trash-restore = Restore
data-notebooks-trash-delete-forever = Delete forever
data-notebooks-trash-title = Trash
data-notebooks-trash-detail = Pages are deleted automatically after { $days } days. Until then you can restore them with their subpages.
data-notebooks-trash-empty = Empty Trash
data-notebooks-trash-read-failed = Couldn't read the Trash: { $error }
data-notebooks-trash-is-empty = The Trash is empty
data-notebooks-trash-no-match = No page matches your search
data-notebooks-trash-confirm-title = Delete forever?
data-notebooks-trash-confirm-empty-title = Empty the Trash?
data-notebooks-trash-today = deleted today
data-notebooks-trash-tomorrow = deleted tomorrow
data-notebooks-trash-restored-root-gone = “{ $title }” restored at the root level (its parent page no longer exists)
data-notebooks-trash-restored-root = “{ $title }” restored at the root level
data-notebooks-trash-returns-root = will return to the root level
data-notebooks-trash-root = root level
data-notebooks-trash-confirm-one = “{ $title }” and its subpages will be permanently deleted, with all their versions. This can't be undone.
data-notebooks-trash-in-days = { $count ->
        [one] deleted in { $count } day
       *[other] deleted in { $count } days
    }
data-notebooks-trash-subpages = { $count ->
        [one] { $count } subpage
       *[other] { $count } subpages
    }
data-notebooks-trash-emptied = { $count ->
        [one] Trash emptied ({ $count } page deleted)
       *[other] Trash emptied ({ $count } pages deleted)
    }
data-notebooks-trash-confirm-empty = { $count ->
        [one] { $count } page will be permanently deleted from the Trash, with its versions. This can't be undone.
       *[other] { $count } pages will be permanently deleted from the Trash, with their versions. This can't be undone.
    }

data-notebooks-synced-name = Synced notebook
