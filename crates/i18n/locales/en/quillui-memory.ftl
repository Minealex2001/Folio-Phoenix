# Quill: interfaz.

quillui-memory-f-all = All
quillui-memory-f-chat = Chats
quillui-memory-f-page = Notes
quillui-memory-f-meeting = Meetings
quillui-memory-f-import = Imported
quillui-memory-f-manual = Manual
quillui-memory-f-pinned = Pinned
quillui-memory-o-chat = From a chat
quillui-memory-o-page-named = From “{ $label }”
quillui-memory-o-page = From a note
quillui-memory-o-meeting = From a meeting
quillui-memory-o-import-named = Imported from { $label }
quillui-memory-o-import = Imported from another AI
quillui-memory-o-manual = Added manually
quillui-memory-fake-provider = the test provider
quillui-memory-learnt-extracted = Extracted with { $name }
quillui-memory-learnt = Learned with { $name }
quillui-memory-day-today = today
quillui-memory-day-yesterday = yesterday
quillui-memory-g-pinned = Pinned
quillui-memory-g-recent = Recent
quillui-memory-g-older = Older
quillui-memory-err-no-notebook = there is no notebook open
quillui-memory-err-timeout = the notebook didn’t respond in time
quillui-memory-fail-edit = Couldn’t edit the memory.
quillui-memory-fail-pin = Couldn’t pin the memory.
quillui-memory-fail-delete = Couldn’t delete the memory.
quillui-memory-fail-restore = Couldn’t restore the memory.
quillui-memory-fail-add = Couldn’t add the memory.
quillui-memory-fail-other = Couldn’t make the change.
quillui-memory-learnt-bar = { $count ->
        [one] Quill learned 1 new thing { $from }. It’s marked as new.
       *[other] Quill learned { $count } new things { $from }. They’re marked as new.
    }
quillui-memory-from-chat = from a chat
quillui-memory-from-page-named = from “{ $label }”
quillui-memory-from-page = from a note
quillui-memory-from-meeting = from a meeting
quillui-memory-toast-edited = Memory updated. Quill now uses the new version.
quillui-memory-toast-pinned = Pinned: Quill will always keep it in mind.
quillui-memory-toast-unpinned = No longer pinned.
quillui-memory-toast-added = Memory added. Quill now takes it into account.
quillui-memory-toast-no-chat = That conversation no longer exists.
quillui-memory-toast-no-meeting = That meeting is no longer in the notebook.
quillui-memory-toast-learning-on = Quill learns from { $what }.
quillui-memory-toast-learning-off = Quill stops learning from { $what }. What it already knows stays.
quillui-memory-what-chats = chats
quillui-memory-what-pages = notes
quillui-memory-what-meetings = meetings
quillui-memory-crumb = Memory
quillui-memory-title = Quill’s memory
quillui-memory-intro = What Quill knows about you and “{ $name }”. It learns it only from your chats, notes and meetings. Here you can see it, correct it or delete it; if a memory is wrong, Quill stops using it as soon as you change it.
quillui-memory-empty-filter = There are no memories in “{ $filter }”.
quillui-memory-empty-search = Nothing in memory matches “{ $query }”.
quillui-memory-empty-search-filter = Nothing in memory matches “{ $query }” with this filter.
quillui-memory-count = { $count ->
        [0] Memory is empty
        [one] 1 memory
       *[other] { $count } memories
    }
quillui-memory-learning = Quill is learning…
quillui-memory-paused-busy = Learning is paused: your computer is busy with another program.
quillui-memory-results = { $count ->
        [one] 1 result
       *[other] { $count } results
    }
quillui-memory-add-title = Add a memory
quillui-memory-add-hint = Enter saves · Esc cancels. One fact per memory, understandable on its own.
quillui-memory-edit-hint = Enter saves · Esc cancels
quillui-memory-open-chat = Open the chat “{ $label }”
quillui-memory-open-meeting = Open the meeting “{ $label }”
quillui-memory-open-origin = Open the source
quillui-memory-edited-by-you = edited by you
quillui-memory-new = New
quillui-memory-unpin = Unpin
quillui-memory-pin = Pin: Quill always keeps it in mind
quillui-memory-correct = Edit
quillui-memory-ph-search = Search memory…
quillui-memory-ph-add = Something Quill should know about you…
quillui-memory-ph-edit = The corrected memory
quillui-memory-close-notice = Dismiss notice
quillui-memory-show-more = Show more ({ $rest })
quillui-memory-clear-search = Clear search
quillui-memory-add-btn-tip = Add a memory manually
quillui-memory-empty-chat = Talk to Quill
quillui-memory-empty-add = Add one manually
quillui-memory-empty-import = Import from another AI
quillui-memory-empty-title = Quill doesn’t remember anything about this notebook yet
quillui-memory-empty-desc = It will learn from your chats, notes and meetings: who owns what, what was decided, how you like to work. Everything will appear here with its source, so you can correct or delete it.
quillui-memory-card-learns = Learns from
quillui-memory-card-learns-desc = Turn a source off and Quill stops learning from it. What it already knows stays until you delete it.
quillui-memory-learns-off = Quill is off or has no model: it learns nothing until you set it up.
quillui-memory-learns-no-model = Not learning: it needs a model, on this computer or in the cloud.
quillui-memory-learns-needs-far = It learns with a cloud model or with your key.
quillui-memory-learn-with = Learn with { $name }
quillui-memory-learn-trouble = It can’t learn right now: { $error } It will try again later.
quillui-memory-card-import = Import from another AI
quillui-memory-card-import-desc = Bring in what ChatGPT, Claude or Gemini remember about you. You see the list before anything is saved.
quillui-memory-card-stored = Where it’s stored
quillui-memory-card-stored-desc = Inside “{ $name }”, encrypted with it. Another notebook has its own memory and Quill doesn’t mix the two. It travels with backups.
quillui-memory-card-uses = How it uses it
quillui-memory-card-uses-desc = Quill searches memory the same way as your pages and cites it when it uses it. Pinned memories are always kept in mind. In a temporary chat it neither uses nor extends it.
quillui-memory-settings-btn = Memory settings
quillui-memory-src-off-cloud = off: it would go to { $provider }
quillui-memory-warn = To learn from { $what }, Quill will send its text to { $provider }. It leaves your computer and is handled by that provider. With a model on this computer, nothing leaves.
quillui-memory-warn-send = Send to { $provider }
quillui-memory-deleted = Memory deleted. Quill no longer uses it.
quillui-memory-options = Memory options
quillui-memory-reach = How I write to each person
quillui-memory-reach-desc = Kept the first time you choose
quillui-memory-reach-forget = Forget
