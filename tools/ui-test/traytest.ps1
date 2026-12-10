# Tray, close-to-tray, single instance and --background, end to end on processes this script starts.
# Usage: pwsh -NoProfile -File tools/ui-test/traytest.ps1 -Exe <folio.exe> -Out <dir> [-Phase basic|minimize|closeoff|background]
param([string]$Exe, [string]$Out, [string]$Phase = "basic")
. "$PSScriptRoot\traylib.ps1"
$env:FOLIO_TEST_NO_FOREGROUND = "1"; $env:FOLIO_TEST_NO_CLIPBOARD = "1"; $env:FOLIO_AUTO_NOTEBOOK = "1"
New-Item -ItemType Directory -Force $Out | Out-Null
function Check($name, $ok) { "{0} {1}" -f ($(if ($ok) { "OK  " } else { "FAIL" })), $name }
function NewData($tag, $settings) { $d = Join-Path $Out "data-$tag"; New-Item -ItemType Directory -Force $d | Out-Null
  if ($settings) { Set-Content (Join-Path $d "settings.json") $settings }; $d }

try {
switch ($Phase) {
 "basic" {
  $d = NewData basic $null
  $p = Start-Folio $Exe @('--data-dir', $d) "$Out\basic-err.txt"; Start-Sleep 6
  $tray = Get-Tray $p; $main = Get-Main $p
  Check "tray window exists ($($tray.Class))" ($null -ne $tray)
  Check "tray icon exists" ([TW]::IconExists($tray.Hwnd))
  Check "main window visible at start" ($main.Visible)
  Post $main.Hwnd $WM_CLOSE; Start-Sleep 1.5
  Check "close hides the window" (-not (Get-Main $p).Visible -and -not $p.HasExited)
  Start-Sleep 1
  Check "first-close notice remembered" ((Get-Content "$d\settings.json" -Raw) -match '"trayNoticeShown":\s*true')
  Post $tray.Hwnd $WM_TRAY 0 $NIN_SELECT; Start-Sleep 1.5
  Check "tray click shows the window" ((Get-Main $p).Visible)
  # second launch while hidden: shows the first, exits
  Post $main.Hwnd $WM_CLOSE; Start-Sleep 1.5
  $p2 = Start-Process -FilePath $Exe -ArgumentList @('--data-dir', $d, '--open-largest') -PassThru -RedirectStandardError "$Out\second-err.txt"
  $p2.WaitForExit(10000) | Out-Null; Start-Sleep 1
  Check "second launch exits (code $($p2.ExitCode))" ($p2.HasExited -and $p2.ExitCode -eq 0)
  Check "second launch shows the first window" ((Get-Main $p).Visible)
  Check "one process left" (-not $p.HasExited)
  # a different data folder is another instance
  $d2 = NewData other $null
  $p3 = Start-Folio $Exe @('--data-dir', $d2) "$Out\other-err.txt"; Start-Sleep 5
  Check "different data dir runs side by side" (-not $p3.HasExited -and (Get-Main $p3).Visible)
  Post (Get-Tray $p3).Hwnd $WM_COMMAND 1006; $p3.WaitForExit(10000) | Out-Null
  Check "quit from the menu (other instance) exits" ($p3.HasExited)
  # right-click menu
  Post $tray.Hwnd $WM_TRAY 0 $WM_CONTEXTMENU; Start-Sleep 1
  $menu = Get-Wins $p | ? { $_.Class -eq '#32768' -and $_.Visible }
  Check "right click opens the menu" ($null -ne $menu)
  if ($menu) { Snap $menu[0].Hwnd "$Out\menu.png" }
  Post $tray.Hwnd $WM_CANCELMODE; Start-Sleep 0.5
  # Explorer restart
  [TW]::DeleteIcon($tray.Hwnd) | Out-Null; Start-Sleep 0.5
  $gone = -not [TW]::IconExists($tray.Hwnd)
  Post $tray.Hwnd ([TW]::RegisterWindowMessage("TaskbarCreated")); Start-Sleep 1
  Check "TaskbarCreated puts the icon back (was gone: $gone)" ($gone -and [TW]::IconExists($tray.Hwnd))
  # quit from the menu
  $th = $tray.Hwnd
  Post $th $WM_COMMAND 1006; $p.WaitForExit(15000) | Out-Null
  Check "Salir de Folio exits (code $($p.ExitCode))" ($p.HasExited)
  Check "no icon left" (-not [TW]::IconExists($th))
 }
 "minimize" {
  $d = NewData min '{"minimizeToTray": true}'
  $p = Start-Folio $Exe @('--data-dir', $d) "$Out\min-err.txt"; Start-Sleep 6
  $main = Get-Main $p
  Post $main.Hwnd 0x112 0xF020; Start-Sleep 1.5
  Check "minimise hides to the tray" (-not (Get-Main $p).Visible)
  Post (Get-Tray $p).Hwnd $WM_TRAY 0 $NIN_SELECT; Start-Sleep 1.5
  $m = Get-Main $p; Check "tray click restores it" ($m.Visible -and -not $m.Iconic)
  Post (Get-Tray $p).Hwnd $WM_COMMAND 1006; $p.WaitForExit(15000) | Out-Null; Check "quit" ($p.HasExited)
 }
 "closeoff" {
  $d = NewData off '{"closeToTray": false}'
  $p = Start-Folio $Exe @('--data-dir', $d) "$Out\off-err.txt"; Start-Sleep 6
  $th = (Get-Tray $p).Hwnd
  Post (Get-Main $p).Hwnd $WM_CLOSE; $p.WaitForExit(15000) | Out-Null
  Check "close with the setting off quits (code $($p.ExitCode))" ($p.HasExited)
  Check "no icon left" (-not [TW]::IconExists($th))
 }
 "background" {
  $d = NewData bg $null
  $p = Start-Folio $Exe @('--data-dir', $d, '--background') "$Out\bg-err.txt"; Start-Sleep 6
  $main = Get-Main $p
  Check "--background: running, tray icon, window hidden" (-not $p.HasExited -and [TW]::IconExists((Get-Tray $p).Hwnd) -and -not $main.Visible)
  $p2 = Start-Process -FilePath $Exe -ArgumentList @('--data-dir', $d, '--background') -PassThru; $p2.WaitForExit(10000) | Out-Null
  Check "second --background launch exits and shows nothing" ($p2.HasExited -and -not (Get-Main $p).Visible)
  Post (Get-Tray $p).Hwnd $WM_TRAY 0 $NIN_SELECT; Start-Sleep 2
  Check "opening from the tray shows the window" ((Get-Main $p).Visible)
  Snap (Get-Main $p).Hwnd "$Out\bg-shown.png"
  Post (Get-Tray $p).Hwnd $WM_COMMAND 1006; $p.WaitForExit(15000) | Out-Null; Check "quit" ($p.HasExited)
 }
}
} finally { Stop-MyFolios }
