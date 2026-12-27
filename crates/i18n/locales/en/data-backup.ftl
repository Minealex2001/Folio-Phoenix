# Backups: Settings, restore, notebook Trash.

data-backup-every-integer = Type a whole number.
data-backup-every-range = Between 5 minutes and 30 days.
data-backup-datetime = { $month } { $day }, { $year }, { $time }
data-backup-size-bytes = { $count } bytes
data-backup-restored-name = { $name } (restored { $date })
data-backup-what-notebook = the notebook
data-backup-after-meeting = The backup will be made when the meeting ends.
data-backup-no-documents-choose = The Documents folder of this computer can't be found. Choose a folder for the backups.
data-backup-folder-create-failed = Couldn't create the folder { $folder }: { $error }
data-backup-folder-unavailable = The folder { $folder } isn't available (a disconnected drive?).
data-backup-created = Backup created: { $size }
data-backup-failed = Couldn't create the backup. { $message }
data-backup-use-folder = Use this folder
data-backup-restore-prompt = Restore
data-backup-already-restoring = A backup is already being restored.
data-backup-nb-restored = “{ $name }” is back among your notebooks.
data-backup-nb-restore-failed = Couldn't restore “{ $name }”: { $error }
data-backup-nb-purged = “{ $name }” was permanently deleted.
data-backup-nb-purge-failed = Couldn't delete “{ $name }”: { $error }
data-backup-meeting-running = A meeting is in progress in this notebook. Wait for it to end.
data-backup-nb-trash-failed = Couldn't move “{ $name }” to the Trash: { $error }
data-backup-folder-na = The folder isn't available.
data-backup-unit-minutes = minutes
data-backup-unit-hours = hours
data-backup-unit-days = days
data-backup-every-minutes = { $count ->
    [one] every minute
   *[other] every { $count } minutes
}
data-backup-every-hours = { $count ->
    [one] every hour
   *[other] every { $count } hours
}
data-backup-every-days = { $count ->
    [one] every day
   *[other] every { $count } days
}
data-backup-progress-verifying = Verifying { $what }… { $pct }%
data-backup-progress-copying = Copying { $what }… { $pct }%
data-backup-cancelled = Backup cancelled. Nothing was saved.
data-backup-intro = A backup is a single .foliobackup file with all of “{ $name }”: pages, history and attachments. If the notebook is encrypted, the backup is too.
data-backup-frequency-detail = A backup is made { $every } if anything changed, and also when the notebook is closed or locked. Between 5 minutes and 30 days.
data-backup-no-documents = The Documents folder of this computer can't be found.
data-backup-last = Last backup: { $date }, { $size }, at { $path }
data-backup-none-yet = There are no backups of this notebook yet.
data-backup-last-failed = The last backup failed ({ $date }): { $message }
data-backup-encrypted-tag = encrypted
data-backup-trash-detail = Deleted notebooks are kept for { $days } days and then removed automatically.
data-backup-status-running = Backup { $pct }%
data-backup-purge-title = Permanently delete “{ $name }”?
data-backup-checking-detail = Every file is checked before anything is touched. { $pct }%
data-backup-fact-encrypted-yes = Yes: when you open it, it will ask for the password it had then
data-backup-restored-subtitle = “{ $name }” is now among your notebooks.
data-backup-trash-row = Deleted on { $deleted } · will be removed on { $purge }
data-backup-trash-subtitle = Deleted notebooks are kept here for { $days } days and then removed automatically.
data-backup-folder-gone = This folder isn't available right now (a disconnected drive?). Backups will fail until it's back or you choose another one.
data-backup-change = Change…
data-backup-open-folder = Open folder
data-backup-folder = Folder
data-backup-use-default = Use the default folder
data-backup-auto-section = Automatic backups
data-backup-auto = Make automatic backups
data-backup-auto-detail = Never during a meeting: it waits until it ends.
data-backup-keep = Backups to keep
data-backup-same-disk = A backup on the same disk as Folio won't protect you if that disk fails or the computer is lost. Choose a folder on another disk or a synced folder (OneDrive, Dropbox, iCloud…).
data-backup-now-row = Create a backup now
data-backup-now-btn = Create backup now
data-backup-empty = No backups
data-backup-empty-detail = There are no backups of this notebook in the chosen folder yet.
data-backup-restore = Restore…
data-backup-from-file = Restore from a file
data-backup-from-file-detail = Any .foliobackup file, from this or another notebook. A new notebook is always created; nothing is overwritten.
data-backup-from-file-btn = Restore from a file…
data-backup-now-section = Now
data-backup-list-section = Backups of this notebook
data-backup-danger = Danger zone
data-backup-trash = Notebook Trash
data-backup-open-trash = Open Trash
data-backup-delete-row = Delete this notebook
data-backup-delete-row-detail = It goes to the notebook Trash; you can restore it for 30 days.
data-backup-delete-btn = Delete notebook…
data-backup-section = Backups
data-backup-status-failed = The last backup failed
data-backup-status-folder = Backup folder unavailable
data-backup-open-error = Couldn't open the notebook
data-backup-err-new = New notebook
data-backup-purge-confirm = Delete permanently
data-backup-checking-title = Checking the backup…
data-backup-confirm-title = Restore this backup?
data-backup-confirm-sub = The backup is complete. A new notebook will be created; none is overwritten.
data-backup-fact-notebook = Notebook
data-backup-fact-date = Backup from
data-backup-fact-size = Size
data-backup-restore-as-new = Restore as a new notebook
data-backup-restoring = Restoring…
data-backup-restored-title = Backup restored
data-backup-restored-encrypted = It's encrypted: when you open it, it will ask for the password it had when the backup was made.
data-backup-not-now = Not now
data-backup-open-now = Open it now
data-backup-cannot-restore = Can't restore
data-backup-trash-empty = The Trash is empty.
data-backup-restore-short = Restore
data-backup-no-notebook = No notebook is open
data-backup-no-notebook-detail = Open a notebook to see and create its backups.
data-backup-frequency = Frequency
data-backup-wait-meeting = Wait for the meeting to end
data-backup-full-checked = Full backup, verified when it finishes
data-backup-purge-detail = The notebook, its pages and its attachments will be deleted from this computer. This can't be undone.
data-backup-fact-new = New notebook
data-backup-fact-encrypted = Encrypted
data-backup-keep-detail = { $count ->
        [one] The latest backup of this notebook is kept; the oldest is deleted only after the new one is verified.
       *[other] The latest { $count } backups of this notebook are kept; the oldest is deleted only after the new one is verified.
    }
data-backup-far-section = Server or NAS
data-backup-far-set = Backups on a server or NAS
data-backup-far-set-detail = With WebDAV or in a network folder. Attachments are only sent once.
data-backup-far-set-btn = Set up…
data-backup-far-webdav = WebDAV
data-backup-far-address = Address
data-backup-far-address-hint = nas.local:5005/backups
data-backup-far-user = User
data-backup-far-password = Password
data-backup-far-choose = Choose…
data-backup-far-no-folder = No folder chosen
data-backup-far-connect = Connect
data-backup-far-connecting = Checking…
data-backup-far-on = Back up this notebook
data-backup-far-plain = This notebook has no password: anyone who gets into the server can read it.
data-backup-far-sealed = It goes encrypted, like the notebook.
data-backup-far-last = Last one: { $date }
data-backup-far-none = None yet.
data-backup-far-now = Send one now
data-backup-far-now-btn = Send now
data-backup-far-sending = Sending… { $pct }%
data-backup-far-stop = Stop using it
data-backup-far-stop-ask = Stop using this server?
data-backup-far-stop-detail = The backups it already has stay there.
data-backup-far-here = Backups on the server
data-backup-far-others = { $count ->
    [one] Show the one of another notebook
   *[other] Show those of { $count } other notebooks
}
data-backup-far-others-hide = Hide those of other notebooks
data-backup-far-status = Could not back up to the server
data-backup-far-err-address = That address is not valid.
data-backup-far-err-insecure = Outside your network, the address has to start with https://
data-backup-far-err-password = The password of the server is missing. Set it up again.
data-backup-far-err-auth = The user or the password is not right, or it cannot write there.
data-backup-far-err-full = There is no space left on the server.
data-backup-far-err-not-dav = There is no WebDAV folder there.
data-backup-far-err-server = The server failed (code { $code }).
data-backup-far-err-cert = The certificate of the server is not trusted.
data-backup-far-err-offline = Cannot connect to the server.
data-backup-far-err-denied = There is no permission to write in that folder.
data-backup-far-err-folder = The folder is not available.
