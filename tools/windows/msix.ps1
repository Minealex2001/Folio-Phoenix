# Folio's Microsoft Store package (docs/MICROSOFT_STORE.md).
#
#   pwsh tools\windows\msix.ps1 -Stage <folder with folio.exe and what goes with it> -Version 0.1.0-beta.2
#
# Leaves in -Out the .msix and the .msixupload that is given to Partner Center. They are not signed: the Store signs
# them. The identity is the one Partner Center shows in «Product identity» (it is in every package installed: no secret).
param(
  [Parameter(Mandatory)] [string] $Stage,
  [Parameter(Mandatory)] [string] $Version,
  [string] $Icons = "",
  [string] $Out = "dist\store",
  [string] $Name = "MinealexGames.Folio-PrivateWorkspace",
  [string] $Publisher = "CN=EFF3F915-1B14-4A6A-B8F6-8F232E1B13B0",
  [string] $PublisherName = "Minealex Games",
  [string] $Title = "Folio - Private Workspace"
)
$ErrorActionPreference = "Stop"
$root = Resolve-Path "$PSScriptRoot\..\.."

# Four numbers that always grow. The first cannot be 0 and the last is the Store's, so 0.1.2-beta.3 is 1.1.2003.0 and
# the final 0.1.2, 1.1.2999.0.
if ($Version -notmatch '^(\d+)\.(\d+)\.(\d+)(?:-[a-z]+\.(\d+))?') { throw "not a version: $Version" }
$pre = if ($Matches[4]) { [int]$Matches[4] } else { 999 }
if ([int]$Matches[3] -gt 64 -or $pre -gt 999) { throw "$Version does not fit in a package version" }
$number = "$([int]$Matches[1] + 1).$($Matches[2]).$([int]$Matches[3] * 1000 + $pre).0"

$kit = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\makeappx.exe" | Sort-Object { [version]$_.Directory.Parent.Name } -Descending | Select-Object -First 1
if (-not $kit) { throw "makeappx.exe is missing: install the Windows SDK" }
function Kit($tool, [string[]] $with) {
  & (Join-Path $kit.DirectoryName $tool) @with
  if ($LASTEXITCODE -ne 0) { throw "$tool exited with $LASTEXITCODE" }
}

$work = Join-Path ([IO.Path]::GetTempPath()) "folio-msix-$PID"
$layout = "$work\layout"
New-Item -ItemType Directory -Force $layout, $Out | Out-Null
try {
  Copy-Item -Recurse "$Stage\*" $layout
  if ($Icons) { Copy-Item -Recurse $Icons "$layout\Assets" }
  else {
    Push-Location $root
    try { & cargo run --release -q -p folio-icons -- store "$layout\Assets"; if ($LASTEXITCODE -ne 0) { throw "folio-icons failed" } }
    finally { Pop-Location }
  }
  $xml = [IO.File]::ReadAllText("$root\deploy\msix\AppxManifest.xml")
  foreach ($p in @{ NAME = $Name; PUBLISHER = $Publisher; VERSION = $number; TITLE = $Title; PUBLISHER_NAME = $PublisherName }.GetEnumerator()) {
    $xml = $xml.Replace("{$($p.Key)}", [Security.SecurityElement]::Escape($p.Value))
  }
  [IO.File]::WriteAllText("$layout\AppxManifest.xml", $xml)

  # The index of the logos: which one goes with each scale and size.
  Kit "makepri.exe" @("createconfig", "/cf", "$work\priconfig.xml", "/dq", "en-US", "/o")
  Kit "makepri.exe" @("new", "/pr", $layout, "/cf", "$work\priconfig.xml", "/of", "$layout\resources.pri", "/mn", "$layout\AppxManifest.xml", "/o")
  $msix = Join-Path (Resolve-Path $Out) "Folio-$Version-store.msix"
  Kit "makeappx.exe" @("pack", "/o", "/h", "SHA256", "/d", $layout, "/p", $msix)

  $upload = [IO.Path]::ChangeExtension($msix, ".msixupload")
  Remove-Item $upload -ErrorAction SilentlyContinue
  Compress-Archive -Path $msix -DestinationPath "$work\upload.zip"
  Move-Item "$work\upload.zip" $upload
  Get-Item $msix, $upload | Format-Table Name, Length
  Write-Host "version of the package: $number"
}
finally { Remove-Item -Recurse -Force $work -ErrorAction SilentlyContinue }
