# Folio outside its place: «Move to Applications» (macOS) and «Add to apps» (Linux).
# Screens from `crates/ui/mockup/instalador/` (MAC and LNX); Quill's lines come from there.
# $app is the app's name («Folio», «Folio Nightly»).

relocate-not-now = Not now
relocate-start = Get started
relocate-back = Back
relocate-retry = Retry
relocate-keep-notebooks = Your notebooks stay on your computer
relocate-in-apps = In Applications
relocate-in-menu = In your apps
# $from and $to are versions: «0.1.0 → 0.2.0».
relocate-versions = { $from } → { $to }

## macOS: move to Applications
relocate-mac-title = Put { $app } in Applications
relocate-mac-lead-volume = You're opening it from the disk image. In Applications it updates itself and you'll find it in Launchpad and Spotlight.
relocate-mac-lead-downloads = You're opening it from Downloads. In Applications it updates itself and you'll find it in Launchpad and Spotlight.
relocate-mac-lead-temporary = You're opening it from a temporary place. In Applications it updates itself and you'll find it in Launchpad and Spotlight.
relocate-mac-move = Move to Applications
relocate-mac-q-move = Hi! I'm Quill. Before we start, let's move into Applications: that way I keep myself up to date.
relocate-mac-replace-title = You already have { $app } in Applications
relocate-mac-replace-note = Only the program is replaced. Your notebooks and settings are left alone.
relocate-mac-replace = Replace and open
relocate-mac-q-replace = There's an older Folio in Applications. I'll swap it for this one; I won't touch your notebooks.
relocate-mac-newer-title = Applications already has a newer version
relocate-mac-newer-note = The one in Applications is the same as this one or newer. Better to open that one: your notebooks and settings are left alone.
relocate-mac-open-existing = Open the one in Applications
relocate-mac-q-newer = You already have one that's the same or newer in Applications. Let's open that one.
relocate-mac-moving = Moving to Applications…
relocate-mac-copying = Copying { $app }…
relocate-mac-reopening = Reopening from Applications and ejecting the disk…
relocate-mac-q-moving = Moving in… When I'm done I'll eject the disk, we won't need it.
relocate-mac-moved-title = { $app } is in Applications
relocate-mac-moved-lead-disk = It will keep itself up to date. The disk has been ejected; you can delete the file you downloaded.
relocate-mac-moved-lead = It will keep itself up to date. You can delete the file you downloaded.
relocate-mac-q-moved = I'm home! Now, your first notebook.
relocate-mac-later-lead = You can use { $app } from here, but it won't update itself. You can move it any time from Settings › Updates.
relocate-mac-q-later = Fine, but I can't update myself from here. I'll remind you in Settings.

## Linux: add to apps
relocate-linux-title = Add { $app } to your apps
relocate-linux-lead = You're running it as an AppImage. Add it and it shows up in your menu, updates itself in place and opens your backups.
relocate-linux-fact-folder = Goes in ~/Applications, no password needed
relocate-linux-add = Add to apps
relocate-linux-q-add = Hi! I'm Quill. Add me to your apps and you'll find me in the menu, and I'll keep myself up to date.
relocate-linux-replace-title = You already have { $app } in your apps
relocate-linux-replace-note = Only the program is replaced. Your notebooks and settings are left alone.
relocate-linux-replace = Replace and open
relocate-linux-q-replace = There's an older Folio in your apps. I'll swap it for this one; I won't touch your notebooks.
relocate-linux-newer-title = Your apps already have a newer version
relocate-linux-newer-note = The one in your apps is the same as this one or newer. Better to open that one: your notebooks and settings are left alone.
relocate-linux-open-existing = Open the one in my apps
relocate-linux-q-newer = You already have one that's the same or newer in your apps. Let's open that one.
relocate-linux-adding = Adding to your apps…
relocate-linux-q-adding = Putting myself in the menu…
relocate-linux-done-title = { $app } is now in your apps
relocate-linux-done-lead = Find it in the menu like any other app. You can delete the file you downloaded.
relocate-linux-q-done = I'm in the menu! Now, your first notebook.
relocate-linux-later-lead = You can use { $app } like this; it won't appear in the menu. You can add it any time from Settings › Updates.
relocate-linux-q-later = Fine. I won't be in the menu, but I'll remind you in Settings.

## Both
relocate-later-title = All right
relocate-error-title = I couldn't finish it
# $error is the reason, in a sentence.
relocate-error-lead = { $error } You can retry or carry on as you are.
relocate-q-error = Oops, that didn't work. You can retry or carry on as you are.
relocate-q-language = Sure, English it is.
relocate-error-write = I can't write to that folder.
relocate-error-copy = I couldn't copy { $app }.
relocate-error-open = I couldn't open the new copy.

## Settings › Updates
relocate-settings-mac-title = Move to Applications
relocate-settings-mac-detail = Folio is running from outside Applications, so it doesn't update itself. Move it and it stays current, with Launchpad and Spotlight.
relocate-settings-linux-title = Add to apps
relocate-settings-linux-detail = Folio is running as a loose AppImage, with no menu entry. Add it and it shows up in your apps, opens backups and stays current.

## Linux apps menu entry (.desktop)
relocate-desktop-comment = Notes, tasks, calendar and meetings
