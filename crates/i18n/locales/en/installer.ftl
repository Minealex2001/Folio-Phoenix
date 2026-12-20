# Folio's own Windows installer (crates/setup, docs/INSTALADOR.md). Texts from the mockup
# crates/ui/mockup/instalador/index.html. The installer only runs on Windows: the system's name comes in
# $system so no text writes it by hand (rule of crates/app/src/wording.rs).

## Window
installer-window-install = Install { $app }
installer-window-uninstall = Uninstall { $app }
installer-lang-tip = Idioma / Language
installer-minimize = Minimize
installer-close = Close
installer-lang-said = Sure, English it is.

## Welcome
installer-welcome-chip = Just for you · no administrator rights
installer-welcome-title = Install { $app }
installer-welcome-lead = Your notes, tasks, calendar and meetings, on your computer.
installer-welcome-lead-nightly = Nightly installs separately, with its own data: it doesn't touch your Folio.
installer-welcome-size = Takes { $mb } MB on your disk
installer-welcome-private = Your notebooks stay on your computer
installer-license-before = By installing you accept the
installer-license-link = license agreement
installer-license-after = .
installer-options = Options
installer-install = Install
installer-q-welcome = Hi! I'm Quill. I'll install Folio in a moment and then keep you company inside.
installer-q-welcome-nightly = Hi! Nightly lives on its own, with its own data. This is where we try the newest things.

## Welcome when already installed
installer-update-chip = Installed: { $from } → { $to }
installer-update-title = Update { $app }
installer-update-lead = The installed version is replaced, in the same folder and with the same shortcuts.
installer-update-callout = Your notebooks and settings are left alone.
installer-update-callout-inno = The previous installation (made with the old installer) is removed automatically.
installer-update = Update
installer-q-update = Back again! I'm bringing { $version }. I won't touch your notebooks.

## Options
installer-options-title = Options
installer-options-where = Where to install
installer-options-change = Change…
installer-options-pick = Choose where to install { $app }
installer-options-space = Needs { $need } MB · { $free } free on { $drive }
installer-options-start = Start menu shortcut
installer-options-start-sub = Find it like any other app
installer-options-desktop = Desktop shortcut
installer-options-launch = Open { $app } when done
installer-back = Back
installer-q-options = I'll set it up however you like. If in doubt, the defaults are fine.
installer-q-desktop-on = On the desktop, close at hand.
installer-q-desktop-off = No desktop icon. Tidier.
installer-q-start-on = In the Start menu, where you look for everything.
installer-q-start-off = No Start menu… you'll have to remember where I am.
installer-q-launch-on = As soon as I'm done, see you inside.
installer-q-launch-off = Fine. I'll be here whenever you want.

## License
installer-license-title = License agreement
installer-q-license = The fine print. Take your time.

## Folio is open
installer-busy-chip = It needs to close first
installer-busy-title = { $app } is open
installer-busy-lead = We'll close it for you. Folio saves everything before closing and opens again when we're done.
installer-busy-lead-uninstall = We'll close it for you. Folio saves everything before closing.
installer-busy-callout = If it's recording a meeting it won't close: finish the meeting and the installer will carry on by itself.
installer-busy-continue = Close { $app } and continue
installer-cancel = Cancel
installer-q-busy = Folio is open. I'll close it: it saves everything before it goes.

## Installing
installer-progress-installing = Installing…
installer-progress-updating = Updating…
installer-progress-note = You can get on with other things; we'll let you know when it's done.
installer-progress-cancelling = Undoing…
installer-step-close = Closing the previous version
installer-step-copy = Copying Folio
installer-step-engines = Meetings and Quill engines
installer-step-shortcuts = Shortcuts
installer-step-register = Registering in { $system } Apps
installer-step-mb = { $done } of { $total } MB
installer-q-step-close = First I'll close the previous version.
installer-q-step-copy = Now I'm copying Folio. This is the slow part.
installer-q-step-engines = My engine and the meetings one. Without them I can't hear you or answer.
installer-q-step-shortcuts = Shortcuts, so we can find each other quickly.
installer-q-step-register = Signing myself into { $system } Apps. Almost there.
installer-q-cancelled = Undone. Everything is as it was.

## Done
installer-done-title = { $app } is installed
installer-done-where-start = You'll find it in the Start menu.
installer-done-where-both = You'll find it in the Start menu and on the desktop.
installer-done-where-desktop = You'll find it on the desktop.
installer-done-where-folder = You'll find it in { $dir }.
installer-done-first = When you open it, Quill will help you create your first notebook.
installer-open = Open { $app }
installer-q-done = Done! When you open Folio I'll help you create your first notebook.
installer-q-done-update = Done! You're on { $version }. I'll tell you what's new inside.

## Error
installer-error-title = Couldn't install
installer-error-title-uninstall = Couldn't uninstall
installer-error-space = There's not enough space on drive { $drive }. { $need } MB needed, { $free } MB free. Free up some space or choose another folder.
installer-error-folder = That folder can't be written to. Choose another one or try again.
installer-error-damaged = The installer is damaged. Download it again from Folio's page.
installer-error-inno = The previous version couldn't be removed. Try again.
installer-error-not-installed = There's no { $app } installed here to remove.
installer-error-other = Something went wrong. Try again; if it happens again, look at the details.
installer-error-callout = Nothing was left half-done: your computer is as it was.
installer-details = Details
installer-another-folder = Another folder
installer-retry = Retry
installer-q-error-space = Oops, it doesn't fit. Free up some space or let's try another folder.
installer-q-error-folder = That folder won't let me write. Let's try another one.
installer-q-error-damaged = This installer arrived broken. Download it again and we'll try.
installer-q-error-inno = The previous version doesn't want to leave. I'll try again whenever you like.
installer-q-error-other = Oops, something went sideways. Nothing was left half-done.
installer-q-error-not-installed = There's nothing of mine to pack up here.

## Uninstall
installer-uninstall-title = Uninstall { $app }
installer-uninstall-lead = This removes the program, the shortcuts, its entry in Apps, the .foliobackup file type and starting with { $system }.
installer-uninstall-callout-strong = Your notebooks are not deleted.
installer-uninstall-callout = They stay on your computer and Folio will find them if you install it again.
installer-uninstall = Uninstall
installer-q-uninstall = Leaving? Your notebooks stay on your computer, in case you come back.
installer-progress-uninstalling = Uninstalling…
installer-ustep-close = Closing Folio
installer-ustep-files = Removing files
installer-ustep-entries = Removing shortcuts and registry entries
installer-q-uninstalling = Packing up my things…
installer-udone-title = { $app } has been uninstalled
installer-udone-lead = Your notebooks are still on your computer. If you ever come back, they'll be there.
installer-udone-open-data = Open the notebooks folder
installer-q-udone = See you soon. I'll be waiting here.
