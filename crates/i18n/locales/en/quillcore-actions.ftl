# Quill: what the permission cards say (one line per change).
quillcore-actions-add-blocks = { $count ->
    [one] Add 1 block to { $page }
   *[other] Add { $count } blocks to { $page }
}
quillcore-actions-edit-block = Change a block in { $page }
quillcore-actions-remove-blocks = { $count ->
    [one] Remove 1 block from { $page }
   *[other] Remove { $count } blocks from { $page }
}
quillcore-actions-create-page = Create the page { $page }
quillcore-actions-root = the root
quillcore-actions-set-icon = Set the icon { $icon } on { $page }
quillcore-actions-remove-icon = Remove the icon from { $page }
quillcore-actions-create-task = Create the task { $title } in { $page }
quillcore-actions-update-task = Update a task in { $page }
quillcore-actions-trash-with-subpages = { $count ->
    [one] Move { $page } and 1 subpage to the Trash
   *[other] Move { $page } and { $count } subpages to the Trash
}
quillcore-actions-trash = Move { $page } to the Trash
quillcore-actions-delete-with-subpages = { $count ->
    [one] Permanently delete { $page } and 1 subpage
   *[other] Permanently delete { $page } and { $count } subpages
}
quillcore-actions-empty-trash = { $count ->
    [one] Empty the Trash (1 page)
   *[other] Empty the Trash ({ $count } pages)
}
quillcore-actions-setting-theme = Theme
quillcore-actions-setting-accent = Accent
quillcore-actions-setting-font = Title font
quillcore-actions-appearance = Change the appearance: { $changes }

quillcore-actions-dest-start = At the start
quillcore-actions-dest-end = At the end
quillcore-actions-dest-after = After { $block }
quillcore-actions-move-start = to the start of { $page }
quillcore-actions-move-end = to the end of { $page }
quillcore-actions-move-after = after { $block } in { $page }
quillcore-actions-move-blocks = { $count ->
    [one] Move 1 block { $place }
   *[other] Move { $count } blocks { $place }
}
quillcore-actions-convert-block = Convert a block in { $page } to { $kind }
quillcore-actions-restore-with-subpages = { $count ->
    [one] Restore { $page } and 1 subpage from the Trash
   *[other] Restore { $page } and { $count } subpages from the Trash
}
quillcore-actions-restore = Restore { $page } from the Trash
quillcore-actions-trash-name = Trash
quillcore-actions-change-fields = Change { $what } of { $page }
quillcore-actions-restore-version = Restore { $page } to the version from { $when }
quillcore-actions-untitled-event = (untitled)
quillcore-actions-ev-days = From { $from } to { $to } (all day)
quillcore-actions-ev-all-day = { $day } (all day)
quillcore-actions-ev-same-day = { $day }, { $from } to { $to }
quillcore-actions-ev-span = From { $from_day } at { $from } to { $to_day } at { $to }
quillcore-actions-ev-at = { $day }, at { $time }
quillcore-actions-ev-repeats = Repeats
quillcore-actions-ev-where = Where: { $value }
quillcore-actions-ev-calendar = Calendar: { $value }
quillcore-actions-ev-absent = Does not exist
quillcore-actions-ev-deleted = Deleted
quillcore-actions-create-event = Create the event { $title } in { $calendar }
quillcore-actions-edit-event = Change the event { $title }{ $scope }
quillcore-actions-delete-event = Delete the event { $title }{ $scope }
quillcore-actions-scope-one = {" "}(this occurrence only)
quillcore-actions-scope-following = {" "}(this and following occurrences)
quillcore-actions-field-width = Full width
quillcore-actions-field-tags = Tags
quillcore-actions-field-description = Description
quillcore-actions-kind-paragraph = Paragraph
quillcore-actions-kind-h1 = Heading 1
quillcore-actions-kind-h2 = Heading 2
quillcore-actions-kind-h3 = Heading 3
quillcore-actions-kind-bullet = Bulleted list
quillcore-actions-kind-numbered = Numbered list
quillcore-actions-kind-todo = To-do
quillcore-actions-kind-quote = Quote
quillcore-actions-kind-callout = Callout
quillcore-actions-kind-toggle = Toggle
quillcore-actions-kind-code = Code
quillcore-actions-kind-block = Block
quillcore-actions-duplicate-page = Duplicate the page { $page }
quillcore-actions-create-folder = Create the folder { $page }
