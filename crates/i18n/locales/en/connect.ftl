# Tasks from other services and notices to a channel (crates/connect)
connect-err-address = That address does not work.
connect-err-key = The key does not work, or is not allowed to do this.
connect-err-gone = It is not there, or this key cannot see it.
connect-err-busy = Too many requests. Folio will try again later.
connect-err-no-way = It cannot go to that status from the one it has there.
connect-err-refused = It was not accepted (error { $status }).
connect-err-refused-why = It was not accepted: { $why }
connect-err-network = No answer. Check the connection and the address.
connect-err-odd = It answered something Folio does not understand.
connect-state-open = Open
connect-state-closed = Closed

connect-err-here = It could not be saved in the notebook.
connect-no-key = The { $name } key is missing on this device. Add it in Integrations.
connect-synced =
    { $came ->
        [0] Up to date
        [one] 1 task came in
       *[other] { $came } tasks came in
    }{ $changed ->
        [0] { "" }
        [one] { " " }· 1 change
       *[other] { " " }· { $changed } changes
    }
connect-retry = Try again
connect-done = Done
connect-remove = Remove

# Notices: what reaches the channel
connect-say-hello = Folio will post here what you choose.
connect-say-test = A test from Folio.
connect-say-due = Due: { $title } ({ $page })
connect-say-new = New task: { $title } ({ $page })
connect-say-done = Done: { $title } ({ $page })
connect-say-due-many = { $n } tasks are due.
connect-say-new-many = { $n } new tasks.
connect-say-done-many = { $n } tasks done.
connect-say-copy-failed = A backup failed.
connect-say-sync-failed = Sync has stopped.

# Board
connect-menu = Bring tasks from…
connect-menu-linked = { $name } tasks…
connect-pill-bad = has problems
connect-pill-tip = Sync with { $name }
connect-ago-now = now
connect-ago-min = { $n } min ago
connect-ago-hours = { $n } h ago
connect-card-pull = { $key } · pull request
connect-clash = In conflict
connect-clash-here = Here: { $text }
connect-clash-there = In { $name }: { $text }
connect-clash-keep-here = Here
connect-clash-text = this text
connect-clash-other-text = another text

# «Bring tasks from…» panel
connect-panel-title = Bring tasks from { $name }
connect-panel-title-none = Bring tasks
connect-panel-not-yours = Someone else keeps it in sync.
connect-panel-connect-first = Connect Jira, GitHub, GitLab, Trello or YouTrack first.
connect-panel-connect = Connect
connect-panel-conn = Account
connect-panel-repo = Repository
connect-panel-project = Project
connect-panel-board = Board
connect-panel-choose = Choose
connect-panel-search = Search
connect-panel-asking = Asking…
connect-panel-no-places = This key cannot see any.
connect-panel-none-found = No results
connect-panel-pulls = Bring pull requests too
connect-panel-merges = Bring merge requests too
connect-panel-columns = Each column, in { $name }
connect-panel-nothing = Nothing
connect-panel-create = Create new cards there
connect-panel-off = Stop syncing
connect-panel-bring = Bring tasks
connect-panel-bring-n =
    { $n ->
        [one] Bring 1 task
       *[other] Bring { $n } tasks
    }
connect-state-label = Label “{ $name }”

# Settings › Integrations
connect-tasks = Tasks
connect-notices = Notices
connect-card-jira = Issues from your projects, in the cloud or on your server.
connect-card-github = Issues and pull requests from your repositories.
connect-card-gitlab = Issues and merge requests, also on your server.
connect-card-trello = Lists and cards, with their checklists.
connect-card-youtrack = Issues from your projects.
connect-card-channel = Notices in a channel.
connect-card-teams = Notices in a channel, with Workflows.
connect-field-address-of = Address: { $example }
connect-field-address-own = Address, if not { $home }
connect-field-email = Email (empty for your own server)
connect-field-key = Key
connect-field-token = Token
connect-field-webhook = Webhook address
connect-field-missing = The key is missing.
connect-where-key = Create the key
connect-where-webhook = How to create it
connect-key-missing = The key is missing on this device
connect-put-key = Add the key
connect-quit = Remove { $name }?
connect-quit-tasks-stay = The tasks stay, and stop syncing.

# Page of a channel
connect-chan-channel = Channel
connect-chan-elsewhere = Another device posts here
connect-chan-from-here = Post from this one
connect-chan-test = Send a test
connect-chan-sent = Sent
connect-chan-what = What is posted
connect-chan-where = From where
connect-event-due = A task is due
connect-event-new = New task
connect-event-done = Task done
connect-event-comment = New comment
connect-event-trouble = A backup or the sync fails
connect-scope = Pages
connect-scope-all = The whole notebook
connect-scope-page = { $name } and its subpages
connect-scope-gone = A page that is no longer there

# Apps of this computer that send pages
connect-apps = Apps on this computer
connect-apps-allow = Let other apps send pages
connect-apps-ask = Folio asks the first time one tries.
connect-apps-revoke = Remove permission
connect-apps-sent =
    { $n ->
        [0] No pages in this notebook
        [one] Has created 1 page
       *[other] Has created { $n } pages
    }
connect-app-notify = “{ $name }” wants to send pages to Folio.
connect-app-send = Let “{ $name }” send pages?
connect-app-send-note = It will be able to create pages in the open notebook and change the ones it creates.
connect-app-change = Let “{ $name }” change “{ $page }”?
connect-app-change-note = A version is kept in the history first.
connect-add-channel = Add another channel
connect-say-comment = { $n ->
    [one] New comment on “{ $page }”
   *[other] { $n } new comments on “{ $page }”
}
