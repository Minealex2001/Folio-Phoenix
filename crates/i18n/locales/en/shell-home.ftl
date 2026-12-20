shell-home-tasks = { $count ->
        [one] { $count } task
       *[other] { $count } tasks
    }
shell-home-events = { $count ->
        [one] { $count } event
       *[other] { $count } events
    }
shell-home-more-tasks = { $count ->
        [one] more than { $count } task
       *[other] more than { $count } tasks
    }
shell-home-more-events = { $count ->
        [one] more than { $count } event
       *[other] more than { $count } events
    }
shell-home-all-done = All of today's tasks are done.
shell-home-nothing-left = Nothing left for today.
shell-home-nothing-today = You have nothing today.
shell-home-lead-fresh = Today you have
shell-home-lead-one-left = Today you still have
shell-home-lead-more-left = Today you still have
shell-home-and = and
shell-home-all-done-one-left = All of today's tasks are done. You still have
shell-home-all-done-more-left = All of today's tasks are done. You still have
shell-home-image-open-failed = Couldn't open your Home picture; the landscape is back.
shell-home-image-use = Use on Home
shell-home-image-no-folder = Folio has nowhere to store the picture.
shell-home-image-cannot-open = Folio can't open that picture. Try another one: PNG, JPG, WebP, GIF or BMP, up to 64 MB.
shell-home-frame-hint = Drag the picture up or down
shell-home-customise = Customize
shell-home-image-stored = Folio keeps a copy on this computer, unencrypted and outside your notebooks.
shell-home-image-copying = Copying the picture…
shell-home-image-change = Change…
shell-home-image-own = Use your own picture…
shell-home-frame = Frame
shell-home-back-to-landscape = Back to the landscape
shell-home-your-image = Your picture
shell-home-nothing-to-frame = It is so wide that its full height is already visible: nothing to frame.
shell-home-scene = Scene
shell-home-color = Color
shell-home-motion-still = Still: “Reduce motion” is on in Settings.
shell-home-motion-image = The picture follows the mouse a little.
shell-home-motion-landscape = The landscape moves slowly and follows the mouse a little.
shell-home-motion = Motion
shell-home-new-event-placeholder = New event… try “dinner tomorrow 9pm”
shell-home-new-task-placeholder = New task… try “tomorrow”, p1, #tag
shell-home-task-note = Task
shell-home-all-day = All day
shell-home-until = Until { $time }
shell-home-join = Join
shell-home-join-to = Join { $name }
shell-home-prio-highest = Highest priority
shell-home-prio-high = High priority
shell-home-prio-medium = Medium priority
shell-home-prio-low = Low priority
shell-home-prio-lowest = Lowest priority
shell-home-task-hint = Enter adds it to “{ $inbox }” · Esc closes · { $shortcut } opens Tasks
shell-home-event-hint = Enter creates it in your first calendar (timed, or all-day) · Esc closes
shell-home-add-task = Add task
shell-home-open-calendar = Open calendar
shell-home-loading = Loading your day…
shell-home-create-event = Create an event
shell-home-nothing-today-block = No tasks or events for today.
shell-home-open-tasks = Open tasks
shell-home-view-open-tasks = { $count ->
        [one] View the open task
       *[other] View all { $count } open tasks
    }
shell-home-next-days = Coming up
shell-home-notes-of = Notes from { $date }
shell-home-keep-writing = Keep writing
shell-home-view-recent = View recent
shell-home-no-notes-that-day = No notes were edited that day.
shell-home-no-notes-yet = You haven't edited any notes yet.
shell-home-legend-events = Events
shell-home-legend-notes = Edited notes
shell-home-capture-note = Note
shell-home-capture-event = Event
shell-home-quick-capture = Quick capture
shell-home-empty-title = Your notebook is empty
shell-home-empty-detail = Create your first note or add a task with quick capture.
shell-home-create-note = Create a note
