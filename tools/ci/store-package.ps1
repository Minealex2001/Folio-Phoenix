# The Microsoft Store package on a throwaway machine (release.yml): signed with a certificate made here, installed,
# started, «Abrir al iniciar» on, and uninstalled. Never to be run on a person's computer.
param([Parameter(Mandatory)] [string] $Msix)
$ErrorActionPreference = "Stop"
if (-not $env:CI) { throw "only for CI: it trusts a certificate and installs Folio" }
function Fail($m) { Write-Host "::error::$m"; exit 1 }

# A copy: what goes to the Store stays unsigned.
$test = "$env:RUNNER_TEMP\folio-store-test.msix"
Copy-Item $Msix $test -Force
Add-Type -AssemblyName System.IO.Compression.FileSystem
$zip = [IO.Compression.ZipFile]::OpenRead($test)
$reader = [IO.StreamReader]::new($zip.GetEntry("AppxManifest.xml").Open())
$id = ([xml]$reader.ReadToEnd()).Package.Identity
$reader.Dispose(); $zip.Dispose()

$cert = New-SelfSignedCertificate -Type Custom -Subject $id.Publisher -KeyUsage DigitalSignature -CertStoreLocation "Cert:\CurrentUser\My" -TextExtension @("2.5.29.37={text}1.3.6.1.5.5.7.3.3", "2.5.29.19={text}")
Export-Certificate $cert -FilePath "$env:RUNNER_TEMP\folio-test.cer" | Out-Null
Import-Certificate "$env:RUNNER_TEMP\folio-test.cer" -CertStoreLocation "Cert:\LocalMachine\TrustedPeople" | Out-Null
$signtool = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\signtool.exe" | Sort-Object FullName -Descending | Select-Object -First 1
& $signtool.FullName sign /fd SHA256 /sha1 $cert.Thumbprint $test
if ($LASTEXITCODE -ne 0) { Fail "the test copy could not be signed" }

# The Store brings this one by itself. https://learn.microsoft.com/troubleshoot/developer/visualstudio/cpp/libraries/c-runtime-packages-desktop-bridge
if (-not (Get-AppxPackage Microsoft.VCLibs.140.00.UWPDesktop | Where-Object Architecture -eq X64)) {
  Invoke-WebRequest "https://aka.ms/Microsoft.VCLibs.x64.14.00.Desktop.appx" -OutFile "$env:RUNNER_TEMP\vclibs.appx"
  Add-AppxPackage "$env:RUNNER_TEMP\vclibs.appx"
}
Add-AppxPackage $test
$pkg = Get-AppxPackage $id.Name
if (-not $pkg) { Fail "the package was not installed" }
if ($pkg.Version -ne $id.Version) { Fail "installed $($pkg.Version) and not $($id.Version)" }
echo "ok: installed $($pkg.PackageFullName)"

function Ours { Get-Process folio -ErrorAction SilentlyContinue | Where-Object { $_.Path -and $_.Path.StartsWith($pkg.InstallLocation, "OrdinalIgnoreCase") } }
Start-Process "shell:AppsFolder\$($pkg.PackageFamilyName)!Folio"
Start-Sleep -Seconds 25
if (-not (Ours)) { Fail "Folio does not run from the package" }
$own = "$env:LOCALAPPDATA\Packages\$($pkg.PackageFamilyName)\LocalCache\Local\FolioStore"
if (-not (Test-Path "$own\logs")) { Fail "its data is not in $own" }
if (Test-Path "HKCU:\Software\Classes\Folio.Backup") { Fail "it registered the backup files outside its package" }
echo "ok: Folio runs, with its data in its own folder"

$state = "HKCU:\Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\SystemAppData\$($pkg.PackageFamilyName)\FolioStart"
Invoke-CommandInDesktopPackage -PackageFamilyName $pkg.PackageFamilyName -AppId Folio -Command "$($pkg.InstallLocation)\folio.exe" -Args "--autostart on"
for ($i = 0; $i -lt 20 -and (Get-ItemProperty $state -ErrorAction SilentlyContinue).State -ne 2; $i++) { Start-Sleep -Seconds 1 }
if ((Get-ItemProperty $state -ErrorAction SilentlyContinue).State -ne 2) { Fail "the startup task was not turned on" }
echo "ok: it starts with Windows when asked to"

Ours | Stop-Process -Force
Start-Sleep -Seconds 2
Remove-AppxPackage $pkg.PackageFullName
if (Get-AppxPackage $id.Name) { Fail "the package is still there" }
echo "ok: uninstalled"
