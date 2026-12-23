# Folio Cloud: "Your data" in Settings › Folio Cloud › Account (change the address, download the data, delete the account).

cloud-yours-section = Your data
cloud-yours-looking = Looking at your account…

## Change the address
cloud-yours-email-title = Change your email
cloud-yours-email-sub = You sign in with { $email } now.
cloud-yours-email-new = New email
cloud-yours-email-done = Email changed
# $new: the new address; $old: the one before.
cloud-yours-email-done-sub = You will sign in with { $new }. We have told { $old }.

## Download my data
cloud-yours-export-title = Download my data
cloud-yours-export-row-sub = Your notebooks and what the server knows about you.
cloud-yours-export-last = Last download: { $date }.
cloud-yours-export-open = Download…
cloud-yours-export-sub = A folder with your notebooks and a summary of your account.
cloud-yours-export-note = Each notebook is a backup (.foliobackup) that opens in any Folio. Encrypted ones stay encrypted. The ones shared with you belong to their owner.
cloud-yours-export-encrypted = With a password
cloud-yours-export-locked = It has a password: add it to this computer first.
cloud-yours-export-choose = Choose a folder…
cloud-yours-export-here = Download here
# Name of the folder; $date: "2026-12-22 18-30-05".
cloud-yours-export-folder = My Folio data { $date }
# Name of the file with what the server knows about the account.
cloud-yours-export-file = account.json
cloud-yours-export-account = Your account
cloud-yours-export-done = Data downloaded
cloud-yours-export-some = Some notebooks are missing
cloud-yours-export-failed = Could not be downloaded: { $names }.
cloud-yours-export-behind = They may lack the latest changes: { $names }.
cloud-yours-export-open-folder = Open the folder
cloud-yours-export-no-folder = That folder cannot be written to.

## Delete the account
cloud-yours-delete-row-sub = With 30 days to change your mind.
cloud-yours-delete-open = Delete…
cloud-yours-delete-title = Delete your account?
cloud-yours-delete-sub = It goes on { $date }. Until then, sign in again to cancel.
cloud-yours-delete-lost = { $count ->
    [0] What is in Folio Cloud is lost.
    [one] What is in Folio Cloud is lost: 1 notebook.
   *[other] What is in Folio Cloud is lost: { $count } notebooks.
}
cloud-yours-delete-out = All your devices are signed out.
cloud-yours-delete-stay = Notebooks already on your devices stay.
cloud-yours-delete-away = { $count ->
    [one] { $names } is not on this computer.
   *[other] Not on this computer: { $names }.
}
cloud-yours-delete-away-many = { $count } notebooks are not on this computer.
cloud-yours-delete-download = Download my data…
cloud-yours-delete-go = Delete account
cloud-yours-shared-title = First, hand over what you share
cloud-yours-shared-sub = Other people use these notebooks. They need another owner.

## An account that is going
cloud-yours-going = { $email } will be deleted on { $date }. Your notebooks stay on this computer.
cloud-yours-going-sub = Sign in to cancel it.
cloud-yours-going-other = Another account
