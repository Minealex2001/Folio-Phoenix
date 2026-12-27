cal-connect-interval-30 = 30 min
cal-connect-interval-60 = 1 h
cal-connect-interval-360 = 6 h
cal-connect-interval-manual = Manual
cal-connect-default-host = Calendar
cal-connect-events = { $n ->
    [one] 1 event
   *[other] { $n } events
    }
cal-connect-syncing = Syncing…
cal-connect-keep-copy = { $events } kept from the last good copy ({ $age }).
cal-connect-synced = Synced { $age }
cal-connect-never = Not synced yet
cal-connect-url-placeholder = https://… or webcal://… (ends in .ics)
cal-connect-name-placeholder = Calendar name
cal-connect-account-sync-failed = Could not sync the account: { $detail }
cal-connect-save-failed = Could not save: { $detail }
cal-connect-rename-placeholder = Name
cal-connect-removed = “{ $name }” removed from the notebook
cal-connect-remove-failed = Could not remove: { $detail }
cal-connect-paste-url = Paste the calendar’s ICS address
cal-connect-no-provider = This type of calendar is not available
cal-connect-already = You have already connected this calendar: “{ $name }”
cal-connect-step-valid = Valid address
cal-connect-step-downloading = Downloading from { $host }…
cal-connect-step-reading = Reading events… { $events }
cal-connect-step-approx = { $count ->
    [one] { $count } approximated or skipped
   *[other] { $count } approximated or skipped
    }
cal-connect-step-downloaded = Downloaded from { $host }
cal-connect-connected = “{ $name }” connected
cal-connect-add-failed = Could not save the calendar: { $detail }
cal-connect-refresh-every = Refresh every
cal-connect-retry = Retry
cal-connect-refresh-now = Refresh now
cal-connect-rename = Rename
cal-connect-hide = Hide in the calendar
cal-connect-show = Show in the calendar
cal-connect-remove = Remove
cal-connect-color-of = Color of “{ $name }”
cal-connect-confirm-remove = Remove “{ $name }”? Its events will no longer be shown.
cal-connect-label-name = Name
cal-connect-label-color = Color
cal-connect-label-refresh = Refresh
cal-connect-adding = Adding…
cal-connect-add = Add calendar
cal-connect-none-yet = You have not connected any calendar yet.
cal-connect-checking = Checking…
cal-connect-check-retry = Retry
cal-connect-check = Check
cal-connect-add-by-url = Add by ICS address
cal-connect-url-help = In Google Calendar look for “Secret address in iCal format”; in Outlook, “Publish calendar”.
cal-connect-export = Export
cal-connect-export-help = Save your events or the tasks with a date as an .ics file to open them in another app.
cal-connect-export-events = My events (.ics)
cal-connect-export-tasks = Tasks with a date (.ics)
cal-connect-stored-title = What is stored and where
cal-connect-stored-note = The addresses and the copy of the events are stored in this notebook, on this device, and are encrypted if the notebook is encrypted. Folio downloads the file directly from the address you paste: it does not go through any Folio server. These are read-only calendars: to change an event, do it in its original calendar. If you remove one, its local copy is deleted too.
cal-connect-connected-header = Connected
cal-connect-soon = Coming soon
cal-connect-count-subscriptions = { $n ->
    [one] 1 subscription
   *[other] { $n } subscriptions
    }
cal-connect-count-accounts = { $n ->
    [one] 1 account
   *[other] { $n } accounts
    }
cal-connect-ics-name = ICS subscription
cal-connect-sub-icloud = Apple Calendar
cal-connect-sub-caldav = Nextcloud, Fastmail, Radicale and more
cal-connect-sub-microsoft = Outlook and Microsoft 365
cal-connect-sub-google = Coming when Google approves Folio
cal-connect-sub-system = Read-only, the accounts you already have on this computer
cal-connect-sub-ics = Read-only, by web address
cal-connect-accounts-header = Connected accounts
cal-connect-accounts-note = Their calendars are changed, hidden or disconnected in Settings › Integrations.
cal-connect-connect-title = Connect calendars
cal-connect-connect-sub = Choose what you want to connect. Their calendars appear in the side list, with their color.
cal-connect-last-sync = Last sync: { $age }
cal-connect-ics-title = ICS subscriptions
cal-connect-ics-sub = Read-only calendars from a web address. They show alongside your tasks and events.
cal-connect-back = Back
cal-connect-timeout = timed out
cal-connect-sub-google-ready = Google Calendar and Workspace
