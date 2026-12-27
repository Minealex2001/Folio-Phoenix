# Updater (crates/update): errors and reasons the person sees.

store-update-channel-stable = Stable
store-update-channel-beta = Beta
store-update-channel-nightly = Nightly

store-update-err-no-release-key = This version of Folio can’t update itself yet. Download the latest one from the releases page.
store-update-err-dev-build = Development builds don’t update themselves.
store-update-err-bad-index = The list of versions isn’t valid ({ $why }).
store-update-err-bad-signature = The signature of the list of versions isn’t valid: nothing will be installed.
store-update-err-unknown-key = The list of versions is signed with an unknown key ({ $id }): nothing will be installed.
store-update-err-stale-index = The list of versions received is older than one already seen: ignoring it.
store-update-err-wrong-channel = The list for the { $asked } channel was requested but the { $got } one arrived: ignoring it.
store-update-err-no-asset = This version has no installer for this system ({ $platform }).
store-update-err-forbidden-url = Folio doesn’t download from this address: { $url }
store-update-err-redirects = The download redirects too many times.
store-update-err-http = The server responded with an error ({ $code }).
store-update-err-network = Couldn’t connect: { $error }
store-update-err-wrong-size = The download isn’t the expected size ({ $got } bytes instead of { $expected }): discarding it.
store-update-err-hash = The download doesn’t match the signed one (different SHA-256): discarding it.
store-update-err-cancelled = Cancelled.
store-update-err-busy = Can’t update right now: { $what }.
store-update-err-backup-failed = Couldn’t back up “{ $notebook }” before updating ({ $reason }). Nothing was installed.
store-update-err-not-installed = This copy of Folio can’t update itself: { $why }
store-update-err-apply = Couldn’t apply the update: { $error }
store-update-err-io = Disk error: { $error }

store-update-why-unknown-exe = can’t tell where the program is
store-update-why-not-installer = it wasn’t installed with the Folio installer
store-update-why-store = Microsoft Store updates it
store-update-why-not-bundle = it isn’t running from Folio.app
store-update-why-not-appimage = it isn’t running from the Folio AppImage

store-update-apply-cannot-write = can’t write to { $path }: { $error }
store-update-apply-wrong-bundle = the package is “{ $found }”, expected “{ $expected }”
store-update-apply-no-program = the package is missing the program
store-update-apply-many-apps = the ZIP contains more than one .app
store-update-apply-empty-zip = the ZIP is empty
store-update-apply-swap-failed = couldn’t replace { $path } with the new version: { $error }
store-update-apply-nothing-downloaded = there is no downloaded update

store-update-busy-meeting = a meeting is being recorded or processed
store-update-busy-backup = a backup is in progress
store-update-busy-import = an import or export is in progress

store-update-net-resume = the server didn’t resume where requested
store-update-net-cut = the download was cut off ({ $have } of { $total } bytes)

store-update-index-newer-format = format newer than this version of Folio
store-update-index-version = version “{ $version }”
store-update-index-size = size of { $platform }

store-update-not-applied = The update to { $version } wasn’t applied: Folio is still on { $running }.

# Follow-up pass: remaining update errors
store-update-apply-wrong-os-installer = Windows installer on another system
store-update-apply-no-app-folder = folder of Folio.app
store-update-apply-no-appimage-folder = folder of the AppImage
store-update-apply-no-dest-folder = destination has no folder
store-update-apply-cannot-write-dir = cannot write to { $path }: { $error }
store-update-apply-cannot-replace = could not replace { $path }: { $error }
store-update-apply-zip-unreadable = unreadable ZIP: { $error }
store-update-apply-zip-error = ZIP: { $error }
store-update-apply-zip-bad-path = path not allowed in the ZIP: { $name }
store-update-apply-zip-not-one-app = the ZIP does not contain just one .app: { $name }
store-update-apply-zip-bad-link = link not allowed in the ZIP: { $name }
store-update-apply-plist-no-id = Info.plist has no identifier
store-update-apply-path = path
store-update-apply-swap-unsupported = folder swap is only available on macOS and Linux
store-update-apply-restart-prepare = could not prepare the restart: { $error }
store-update-apply-open-failed = could not open { $path }: { $error }
store-update-apply-open-installer = could not open the installer: { $error }
store-update-index-not-list = not a Folio release list
store-update-index-no-files = no files
store-update-index-sha = SHA-256 for { $platform }
store-update-index-not-signed = not a signed Folio list
store-update-index-too-big = too large
store-update-index-unreadable = truncated or unreadable
