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
shell-home-part-calendar = Calendar
shell-home-part-favorites = Favourites
shell-home-part-roots = Main pages
shell-home-part-search = Search
shell-home-part-clock = Clock
shell-home-part-notebook = Notebook status
shell-home-part-news = What’s new
shell-home-part-tip = Tip of the day
shell-home-part-up = Move up
shell-home-part-to-main = Move to the main column
shell-home-part-to-side = Move to the side column
shell-home-part-remove = Remove
shell-home-arrange = Customise Home
shell-home-arrange-reset = As it came
shell-home-arrange-add = Add
shell-home-arrange-all = They are all there.
shell-home-favorites-none = Add them from the menu of each page.
shell-home-search-notebook = Search the notebook
shell-home-notebook-pages = { $count ->
    [one] { $count } page
   *[other] { $count } pages
}
shell-home-notebook-tasks = { $count ->
    [one] { $count } open task
   *[other] { $count } open tasks
}
shell-home-notebook-locked = With a password
shell-home-notebook-plain = No password
shell-home-notebook-cloud = In Folio Cloud
shell-home-notebook-backup = Last backup: { $when }
shell-home-news-title = What’s new in Folio { $version }
shell-home-news-1 = Templates and synced blocks.
shell-home-news-2 = PDFs, videos and audio are seen inside the page.
shell-home-news-3 = More accent colours, your own and an OLED theme.
shell-home-news-4 = Home your way.
shell-home-news-all = All the news
shell-home-tip-1 = Type “/” on an empty line to see every block.
shell-home-tip-2 = Type “@” to link another page.
shell-home-tip-3 = [search] searches from any screen.
shell-home-tip-4 = “Call Ana tomorrow at 10” makes the task with its date and time.
shell-home-tip-5 = Drag a page from the tree into the text and it stays as a link.
shell-home-tip-6 = Open Quill with [quill] and ask about anything in your notebook.
shell-home-tip-7 = Any page can be saved as a template from its menu.
shell-home-tip-8 = A synced block changes in all of its pages at once.
shell-home-tip-9 = The history of each page is in the right panel.
shell-home-tip-10 = Select text to see the format bar.
shell-home-tip-11 = [zen] leaves only the text on screen.
shell-home-tip-12 = Shortcuts are changed in Settings › Shortcuts.
shell-home-part-shortcuts = Shortcuts
shell-home-part-music = Music
shell-home-part-repeats = Repeating
shell-home-part-bookmarks = Bookmarks
shell-home-part-databases = Databases
shell-home-part-activity = Activity
shell-home-go-graph = Graph
shell-home-go-templates = Templates
shell-home-go-folder = Folder
shell-home-go-import = Import
shell-home-go-sync = Sync
shell-home-go-lock = Lock
shell-home-go-settings = Settings
shell-home-quill-tasks = Which task should I start with?
shell-home-quill-week = Sum up my week
shell-home-quill-notes = What did I leave unfinished?
shell-home-quill-open = Another question
shell-home-music-open = Choose music
shell-home-music-connect = Connect Spotify
shell-home-cloud-why = Your notebooks on all your devices, encrypted.
shell-home-cloud-in = Sign in
shell-home-cloud-here = This notebook is only here
shell-home-cloud-conflict = Two changes at once
shell-home-cloud-open = Account
shell-home-repeats-none = No task repeats.
shell-home-bookmarks-none = No bookmarks yet.
shell-home-databases-none = No databases yet.
shell-home-activity-none = Nothing has happened yet.
shell-home-did-edit = Edited
shell-home-did-create = Created
shell-home-did-trash = To the trash
shell-home-did-task = Task done
shell-home-columns = Columns
shell-home-columns-auto = Automatic
shell-home-columns-one = One
shell-home-columns-two = Two
shell-home-clock-twelve = 12-hour
shell-home-clock-seconds = Seconds
shell-home-clock-zone = Time zone
shell-home-clock-am = AM
shell-home-clock-pm = PM
shell-home-database-rows = { $count ->
        [one] { $count } row
       *[other] { $count } rows
    }
shell-home-part-links = Connections
shell-home-part-weather = Weather
shell-home-links-connect = Connect Jira, GitHub…
shell-home-notebook-folders = { $count ->
    [one] { $count } folder
   *[other] { $count } folders
}
shell-home-notebook-done = { $count ->
    [one] { $count } task done
   *[other] { $count } tasks done
}
