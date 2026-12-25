# Folio Cloud: create the account, sign in, get the access back and help another computer (`crates/app/src/cloud/account_dialog/`).

# $n: the current step; $total: how many there are.
cloud-acct-step = Step { $n } of { $total }
cloud-acct-not-now = Not now
cloud-acct-start-over = Start over

## Email
cloud-acct-create-title = Create account
cloud-acct-create-sub = Your email identifies the account. It doesn't give access to your notes.
cloud-acct-signin-title = Sign in to Folio Cloud
cloud-acct-signin-sub-email = With your email.
cloud-acct-signin-sub = With your passkey or your email.
cloud-acct-email = Email
cloud-acct-email-hint = you@email.com
cloud-acct-use-passkey = Use passkey
cloud-acct-away = This is not my computer
cloud-acct-away-detail = Closing the tab signs you out and leaves nothing here.
cloud-acct-away-failed = This browser could not be emptied. Clear the site’s data when you finish.

## Mailed code
cloud-acct-code-title = Check your email
# $email: the address it was sent to.
cloud-acct-code-sub = Type the code we sent to { $email }.
cloud-acct-resend = Resend
# $time: what is left, “0:25”.
cloud-acct-resend-in = Resend ({ $time })
cloud-acct-resent = Code sent.
cloud-acct-change-email = Change the email
cloud-acct-checking = Checking…

## Encryption password
cloud-acct-pw-title = Encryption password
cloud-acct-pw-sub = It opens your notebooks on a new computer. It's required.
cloud-acct-pw-new-account = This email has no account yet. Let's create it.
cloud-acct-pw = Password
cloud-acct-pw-min = At least 10 characters
cloud-acct-pw-repeat = Repeat the password
cloud-acct-pw-mismatch = The two passwords don't match.
cloud-acct-pw-warning = Folio can't recover this password.

## Recovery key
cloud-acct-key-title = Your recovery key
cloud-acct-key-sub = Save it now: it won't be shown again.
cloud-acct-key-saved = I've saved it
cloud-acct-key-note = If you lose your passkeys, the password and this key, nobody will be able to read what's in the cloud.
cloud-acct-key-skip = Continue without a key
# $name: the file name.
cloud-acct-key-pdf-saved = PDF saved: { $name }
cloud-acct-skip-title = Continue without a recovery key?
cloud-acct-skip-body = If you lose your passkeys and the encryption password, nobody will be able to read what's in the cloud: not you, not Folio.
cloud-acct-skip-later = You can create it later in Settings › Folio Cloud › Security.
cloud-acct-skip-back = Go back and save it
cloud-acct-creating = Creating the account
cloud-acct-creating-keys = Making the keys on this computer…

## Passkey
cloud-acct-passkey-title = Create a passkey
cloud-acct-passkey-sub = You'll sign in without typing anything.
cloud-acct-passkey-create = Create passkey
cloud-acct-passkey-created = Passkey created.
cloud-acct-passkey-no-keys = It doesn't open your keys on other computers: there you'll use the encryption password.
cloud-acct-passkey-use-title = Use your passkey
cloud-acct-passkey-with-code = Email me a code
cloud-acct-passkey-system = Continue in the system's window.
cloud-acct-passkey-browser = Continue in the browser.
cloud-acct-passkey-reopen = Open again
cloud-acct-passkey-in-browser = Try in the browser

## Account created, signed in
cloud-acct-created = Account created
cloud-acct-created-sync = Sync the open notebook?
cloud-acct-created-sync-go = Sync
cloud-acct-ready = Done
cloud-acct-ready-sub = This computer has your keys now.
cloud-acct-see-notebooks = See my notebooks

## Opening the keys
cloud-acct-open-title = Open your keys
cloud-acct-open-sub = With your encryption password.
cloud-acct-open-sub-key = With your recovery key.
cloud-acct-open-sub-passkey = Your passkey can't open them on this computer.
cloud-acct-open-sub-exists = This email already has an account. Sign in with your encryption password.
cloud-acct-cant = Can't sign in?
cloud-acct-rec = Recovery key
cloud-acct-rec-hint = 8 groups of 4 characters.
cloud-acct-device = Use a signed-in computer
cloud-acct-device-hint = It gives you a code for this one.
cloud-acct-device-sub = Ask for the code on your other computer.
cloud-acct-device-waiting = Waiting for the code…
cloud-acct-device-shown = Your other computer is showing the code.
cloud-acct-device-code = Code
cloud-acct-device-again = Ask for another code
cloud-acct-newpw-title = Choose a new password
cloud-acct-newpw-sub = It replaces the one you had.
cloud-acct-save-pw = Save password

## Helping another computer
cloud-acct-help-toast = A new computer wants in
cloud-acct-help-show = Show code
cloud-acct-help-sub = Type this code on it. If you didn't ask for it, cancel.
cloud-acct-help-code = CODE
# $time: “4:59”.
cloud-acct-help-left = Expires in { $time }
cloud-acct-help-preparing = Preparing the code…
cloud-acct-help-done = The new computer has your keys now.
cloud-acct-help-over = The new computer didn't sign in

## Dialogs opened from Settings
cloud-acct-confirm-title = Confirm your password
cloud-acct-confirm-sub = Your account's encryption password.
cloud-acct-confirm-go = Confirm
cloud-acct-change-title = Change encryption password
cloud-acct-change-sub = Your passkeys and the recovery key keep working.
cloud-acct-change-current = Current password
cloud-acct-change-new = New password
cloud-acct-change-same = The new one must be different from the current one.
cloud-acct-changed = Password changed
cloud-acct-newkey-title = Make a new key
cloud-acct-newkey-sub = The current key will stop working.
cloud-acct-newkey-go = Make key
cloud-acct-addpk-title = Add a passkey

## Errors
cloud-acct-err-offline = Can't reach the server.
cloud-acct-err-server = The server failed. Try again.
cloud-acct-err-license = This server is stopped: it has no licence. Tell whoever runs it.
cloud-acct-err-refused = The server didn't accept it.
cloud-acct-err-session = The session expired. Sign in again.
cloud-acct-err-other = It couldn't be completed.
cloud-acct-err-code = Wrong code.
cloud-acct-err-code-gone = That code is no longer valid. Ask for another one.
cloud-acct-err-password = Wrong password.
cloud-acct-err-password-left = { $count ->
    [one] Wrong password. One try left.
   *[other] Wrong password. { $count } tries left.
}
cloud-acct-err-password-last = Wrong password. Wait a few minutes to try again.
cloud-acct-err-space = There is no space left in the cloud.
cloud-acct-err-not-folio = That server is not Folio Cloud.
cloud-acct-err-recovery = That key isn't right.
# $time: “14:59”.
cloud-acct-err-locked = Too many tries. Wait { $time }.
cloud-acct-err-exists = This email already has an account.
cloud-acct-err-no-account = This email has no account.
cloud-acct-err-notebook-password = This notebook has its own password.
cloud-acct-err-confirm = Confirm your password first.
cloud-acct-err-cannot-take = That person can't take the notebook: there is no room or their account isn't active.
cloud-acct-err-passkey-cancelled = No passkey was used.
cloud-acct-err-passkey-there = This computer already has a passkey of your account.
cloud-acct-err-passkey-refused = The server doesn't recognise that passkey.
cloud-acct-err-passkey-expired = Time ran out. Try again.
cloud-acct-err-passkey-failed = The system's window failed.
cloud-acct-err-passkey-many = Your account can't have more passkeys.
cloud-acct-err-passkey-off = This server has no passkeys.
cloud-acct-err-browser = The browser couldn't be opened.
cloud-acct-err-link-bad = That's not a code.
cloud-acct-err-link-wrong = Wrong code.
cloud-acct-err-link-exhausted = Too many wrong codes.
cloud-acct-err-link-expired = The code expired.
cloud-acct-err-link-cancelled = It was cancelled on one of the two computers.
cloud-acct-err-link-taken = Another computer is already showing its code.
cloud-acct-err-link-tampered = Someone altered the messages between the two computers. It was stopped.

## An account being deleted
cloud-acct-going-title = Your account is going to be deleted
cloud-acct-going-sub = On { $date }, { $email } goes with what is in the cloud.
cloud-acct-going-note = If you keep it, nothing is lost. You will have to sign in again on your other devices.
cloud-acct-going-let = Let it go
cloud-acct-going-keep = Keep the account
cloud-acct-going-kept = Your account is still here
cloud-acct-err-taken = That email already has another account.
cloud-acct-err-shares = First, hand over the notebooks you share.
cloud-acct-err-deleting = Your account goes on { $date }. Sign in with your password to keep it.

## The key's PDF sheet (the account's; a notebook's is in data-security.ftl)
cloud-acct-pdf-file = Folio Cloud
cloud-acct-pdf-heading = FOLIO CLOUD ACCOUNT
cloud-acct-pdf-created = Created on { $date }
cloud-acct-pdf-lede-1 = This key opens your account if you forget the encryption password. Folio keeps no
cloud-acct-pdf-lede-2 = readable copy, so this sheet is the only one there is.
cloud-acct-pdf-step1-1 = Sign in with your email and,
cloud-acct-pdf-step1-2 = in “Open your keys”, choose
cloud-acct-pdf-step1-3 = “Can't sign in?”.
cloud-acct-pdf-step3-1 = Folio opens the account and asks
cloud-acct-pdf-step3-2 = you to choose a new password.
cloud-acct-pdf-warn-1 = Anyone with this sheet and your email can open your account. Keep it the way you would keep
cloud-acct-paste-code = Paste code
