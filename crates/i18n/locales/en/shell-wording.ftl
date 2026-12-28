# Operating-system dependent texts (crates/app/src/wording.rs). Only this file may write "tray",
# "Windows", "Explorer" or "Ctrl": a test watches for it.
shell-wording-tray-windows = the tray
shell-wording-tray-linux = the tray
shell-wording-tray-macos = the menu bar
shell-wording-tray-icon-windows = the tray icon
shell-wording-tray-icon-linux = the tray icon
shell-wording-tray-icon-macos = the menu bar icon

shell-wording-subject-windows = Windows
shell-wording-subject-macos = macOS
shell-wording-subject-linux = The system

shell-wording-file-manager-windows = File Explorer
shell-wording-file-manager-macos = Finder
shell-wording-file-manager-linux = the file manager

shell-wording-system-windows = Windows
shell-wording-system-macos = macOS
shell-wording-system-linux = Linux

shell-wording-key-store-windows = Windows Credential Manager
shell-wording-key-store-macos = the macOS Keychain
shell-wording-key-store-linux = the system keyring
shell-wording-key-store-web = this browser’s storage

shell-wording-calendar-name-windows = Windows Calendar
shell-wording-calendar-name-macos = macOS Calendar
shell-wording-calendar-name-linux = System calendar
shell-wording-calendar-desc-macos = The accounts you already have in Calendar on your Mac, including work Exchange or Outlook.
shell-wording-calendar-desc-windows = The calendars of the accounts you have added in Windows.
shell-wording-calendar-desc-linux = The calendars from GNOME Calendar and Evolution, with their accounts.
shell-wording-calendar-prompt-macos = macOS will ask whether Folio can access your calendars. The prompt says “full access” because macOS has no read-only permission, but Folio only reads.
shell-wording-calendar-prompt-windows = Windows may ask whether Folio can access your calendar.
shell-wording-calendar-go-allow = Grant access
shell-wording-calendar-go-search = Find calendars
shell-wording-calendar-allow-macos = Allow it in System Settings › Privacy & Security › Calendars, then check again.
shell-wording-calendar-allow-windows = Allow it in Settings › Privacy & security › Calendar, then check again.
shell-wording-calendar-allow-linux = Make sure the system calendar is running, then check again.

shell-wording-show-folder-windows = Show in File Explorer
shell-wording-show-folder-macos = Show in Finder
shell-wording-show-folder-linux = Open folder

# Key names (the internal key is always the Spanish one: «Mayús», «Supr», «Intro»…).
shell-wording-key-shift = Shift
shell-wording-key-delete = Del
shell-wording-key-enter = Enter
shell-wording-key-space = Space
shell-wording-key-click = click
shell-wording-key-or-drag = or drag
shell-wording-key-ctrl = Ctrl

shell-wording-tray-notice-title = Folio is still running in { $tray }
shell-wording-tray-notice-body = Closing the window doesn't quit Folio. To quit completely, use “Quit Folio” in this icon's menu.
shell-wording-tray-close-title = Keep running in { $tray } when the window closes
shell-wording-tray-close-detail-macos = Closing the window doesn't quit Folio. To quit completely, use the menu of its icon in the menu bar.
shell-wording-tray-close-detail-linux = Closing the window doesn't quit Folio. To quit completely, use the tray icon's menu. On GNOME, the icon only shows with the AppIndicator extension.
shell-wording-tray-close-detail-windows = Closing the window doesn't quit Folio. To quit completely, use the tray icon's menu.
shell-wording-minimize-title = Minimize to { $tray }
shell-wording-minimize-detail = When you minimize, the window hides and Folio stays in { $tray }.
shell-wording-tray-intro = Folio can stay available with the window closed: { $icon } opens search, starts a meeting or stops it.
shell-wording-autostart-title-windows = Open Folio when Windows starts
shell-wording-autostart-title-session = Open Folio at login
shell-wording-autostart-detail = Starts in { $tray }, without a window.

shell-wording-general-words-windows = tray background close minimize startup login windows registry log reports crash error privacy
shell-wording-general-words-macos = menu bar tray background close minimize startup login macos registry log reports crash error privacy
shell-wording-general-words-linux = tray background close minimize startup login linux registry log reports crash error privacy

shell-wording-system-theme-note-windows = “System” follows Windows' light or dark mode.
shell-wording-system-theme-note-macos = “System” follows macOS's light or dark mode.
shell-wording-system-theme-note-web = “System” follows your device's light or dark mode.
shell-wording-system-theme-note-linux = “System” follows the desktop's light or dark mode.
shell-wording-theme-note-windows = System follows Windows' light or dark mode.
shell-wording-theme-note-macos = System follows macOS's light or dark mode.
shell-wording-theme-note-linux = System follows the desktop's light or dark mode.

shell-wording-mic-permission-windows = The first time you record, Windows may ask for microphone permission. If “Privacy › Microphone” is off for desktop apps, Folio takes you to that setting.
shell-wording-mic-permission-macos = The first time you record, macOS will ask for permission to use the microphone. You can change it in System Settings › Privacy & Security › Microphone.
shell-wording-mic-permission-linux = On Linux no permission is needed: Folio uses the microphone through the sound server (PipeWire or PulseAudio).
shell-wording-mic-refused = { $system } doesn't let Folio use the microphone. Nothing has been recorded.
shell-wording-mic-refused-fix-macos = You can allow it in System Settings › Privacy & Security › Microphone.
shell-wording-mic-refused-fix-linux = Check the sound server's permissions (PipeWire or PulseAudio).
shell-wording-no-mic = { $system } can't find a microphone. Connect one, or record only the system audio.
shell-wording-no-devices = { $system } can't find any

shell-wording-search-hint-macos = Search with ⌘K
shell-wording-search-hint-other = Search with Ctrl+K
shell-wording-search-task-macos = Try ⌘K to search
shell-wording-search-task-other = Try Ctrl+K to search

shell-wording-quick-title-hello = Windows Hello
shell-wording-quick-title-touch-id = Touch ID
shell-wording-quick-title-mac-password = Mac password
shell-wording-quick-title-keyring = System keyring
shell-wording-quick-button-hello = Use Windows Hello
shell-wording-quick-button-touch-id = Use Touch ID
shell-wording-quick-button-mac-password = Use your Mac password
shell-wording-quick-button-keyring = Open with the keyring
shell-wording-quick-detail-hello = Opens this notebook with your fingerprint, face or Windows PIN. The password still works.
shell-wording-quick-detail-touch-id = Opens this notebook with Touch ID or your Mac password. The notebook password still works.
shell-wording-quick-detail-mac-password = Opens this notebook with your Mac password (this Mac has no Touch ID). The notebook password still works.
shell-wording-quick-detail-keyring = Linux has no fingerprint option: the notebook opens with your session's keyring, without asking while your session is open. A program running as your user could read that key. The password still works.
shell-wording-quick-waiting-hello = Waiting for Windows Hello…
shell-wording-quick-waiting-mac = Waiting for macOS to confirm it's you…
shell-wording-quick-waiting-keyring = Asking the system keyring for the key…
shell-wording-quick-no-keyring = No keyring is running (Secret Service: GNOME Keyring, KWallet or KeePassXC). Install or open one to use it.
shell-wording-quick-mac-no-password = This Mac has no login password or Touch ID, so macOS can't confirm it's you.
shell-wording-quick-hello-missing = Windows Hello isn't set up on this computer. Set it up in Settings › Accounts › Sign-in options.
shell-wording-quick-hello-locked = Windows Hello is locked after too many attempts. Unlock it with your PIN and try again.
shell-wording-quick-hello-error = Windows Hello couldn't complete the operation
