# Folio Nightly para Windows, hecha en este PC: lo mismo que el job `windows` de .github/workflows/release.yml
# (folio.exe con FOLIO_CHANNEL=nightly, trabajador de reuniones con Vulkan, motor de Quill, iconos e instalador
# de Inno Setup), sin firmar y sin publicar nada.
#
#   pwsh -NoProfile -File tools\windows\nightly.ps1             # deja el instalador en target\nightly
#   pwsh -NoProfile -File tools\windows\nightly.ps1 -Instalar   # y además lo instala (sin preguntas) y lo comprueba
#   pwsh -NoProfile -File tools\windows\nightly.ps1 -Instalar -Abrir
#
# La versión es la de la CI: <versión del Cargo.toml>-nightly.<hora del último commit en UTC>, así que una
# Nightly local y la de GitHub del mismo commit se llaman igual. Si hay cambios sin confirmar, entran en la
# compilación pero no en el nombre: el script avisa.
#
# Folio Nightly es otra app (crates/update/src/channel.rs): se instala en %LOCALAPPDATA%\Programs\Folio Nightly,
# con sus propios datos (FolioNightly). No toca Folio ni FolioDev.
#
# Necesita lo mismo que ./x.ps1 (Visual Studio C++, CMake, Vulkan SDK) e Inno Setup 6; si falta Inno Setup, lo
# instala con winget en el ámbito del usuario (fuente oficial, sin administrador).
[CmdletBinding()]
param(
    [switch]$Instalar,
    [switch]$Abrir
)
$ErrorActionPreference = "Stop"
$root = Resolve-Path (Join-Path $PSScriptRoot "..\..")
Set-Location $root
$x = Join-Path $root "x.ps1"
$out = Join-Path $root "target\nightly"
$stage = Join-Path $out "stage"
$reloj = [Diagnostics.Stopwatch]::StartNew()
function Paso($m) { Write-Host "`n== $m ($([int]$reloj.Elapsed.TotalMinutes) min)" -ForegroundColor Cyan }
function Falla($m) { Write-Host "ERROR: $m" -ForegroundColor Red; exit 1 }
function X { pwsh -NoProfile -File $x @args; if ($LASTEXITCODE -ne 0) { Falla "./x.ps1 $($args -join ' ') terminó con $LASTEXITCODE" } }

# -- versión, como el job `meta` de release.yml --
$ws = (Select-String -Path (Join-Path $root "Cargo.toml") -Pattern '^version = "(.*)"' | Select-Object -First 1).Matches[0].Groups[1].Value
$numeric = ($ws -split '[-+]')[0]
# hora del commit en UTC, como `TZ=UTC git show --date=format-local:%Y%m%d%H%M` en la CI
$ct = git show -s --format=%ct HEAD
if ($LASTEXITCODE -ne 0 -or -not $ct) { Falla "no se pudo leer la hora del último commit (¿git?)" }
$utc = [DateTimeOffset]::FromUnixTimeSeconds([long]$ct).UtcDateTime.ToString("yyyyMMddHHmm")
$version = "$ws-nightly.$utc"
$base = "Folio-Nightly-$version"
$commit = git rev-parse --short HEAD
Write-Host "Folio Nightly $version (commit $commit)"
if (git status --porcelain --untracked-files=no) {
    Write-Warning "Hay cambios sin confirmar: entran en esta compilación aunque la versión diga $commit."
}

# -- Inno Setup 6 --
function Buscar-Iscc {
    foreach ($d in "${env:ProgramFiles(x86)}\Inno Setup 6", "$env:ProgramFiles\Inno Setup 6", "$env:LOCALAPPDATA\Programs\Inno Setup 6") {
        if (Test-Path "$d\ISCC.exe") { return "$d\ISCC.exe" }
    }
}
$iscc = Buscar-Iscc
if (-not $iscc) {
    Paso "Instalando Inno Setup 6 para este usuario (winget, JRSoftware.InnoSetup)"
    winget install --id JRSoftware.InnoSetup --exact --scope user --silent --accept-package-agreements --accept-source-agreements --disable-interactivity
    $iscc = Buscar-Iscc
    if (-not $iscc) { Falla "Inno Setup 6 no quedó instalado. Instálalo desde https://jrsoftware.org/isdl.php y vuelve a ejecutar." }
}

# -- compilar, con la identidad de Nightly (crates/app/build.rs y crates/update) --
$env:FOLIO_CHANNEL = "nightly"
$env:FOLIO_VERSION = $version
Paso "Compilando folio.exe (release, Nightly)"
X build --release -p folio-app
Paso "Iconos"
X run --release -q -p folio-icons -- "$out\icons"
Paso "Trabajador de reuniones (Vulkan)"
X worker
Paso "Motor de Quill (llama-server)"
X llm

# -- preparar lo que lleva el instalador --
Paso "Preparando ficheros"
Remove-Item -Recurse -Force $stage -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $stage | Out-Null
foreach ($f in "folio.exe", "folio-meeting-worker.exe", "sherpa-onnx-c-api.dll", "onnxruntime.dll", "folio-llm-worker.exe") {
    if (-not (Test-Path "target\release\$f")) { Falla "falta target\release\$f" }
    Copy-Item "target\release\$f" $stage
}
Copy-Item -Recurse target\release\llama "$stage\llama"
$vi = (Get-Item "$stage\folio.exe").VersionInfo
if ($vi.ProductVersion -ne $version -or $vi.ProductName -ne "Folio Nightly") {
    Falla "folio.exe dice «$($vi.ProductName) $($vi.ProductVersion)»: no es una Nightly $version"
}

# -- instalador --
Paso "Instalador (Inno Setup)"
& $iscc /Q "/DAppVersion=$version" "/DFileVersion=$numeric" "/DSourceDir=$stage" "/DIconFile=$out\icons\folio.ico" `
    "/DChannel=nightly" "/DOutputName=$base-windows-x64-setup" "/O$out" tools\windows\folio.iss
if ($LASTEXITCODE -ne 0) { Falla "ISCC terminó con $LASTEXITCODE" }
$setup = Join-Path $out "$base-windows-x64-setup.exe"
$hash = (Get-FileHash $setup -Algorithm SHA256).Hash.ToLower()
Write-Host "Instalador: $setup ($([math]::Round((Get-Item $setup).Length / 1MB)) MB)" -ForegroundColor Green
Write-Host "SHA-256:    $hash"
Write-Host "Sin firmar: Windows avisará de editor desconocido."

if (-not $Instalar) { Write-Host "`nListo en $([int]$reloj.Elapsed.TotalMinutes) min."; exit 0 }

# -- instalar y comprobar, como «Check the installer» de release.yml (sin desinstalar) --
Paso "Instalando Folio Nightly"
$dir = "$env:LOCALAPPDATA\Programs\Folio Nightly"
$log = Join-Path $out "setup.log"
$p = Start-Process $setup -ArgumentList "/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/CLOSEAPPLICATIONS", "/LOG=`"$log`"" -Wait -PassThru
if ($p.ExitCode -ne 0) { Falla "el instalador terminó con $($p.ExitCode) (registro: $log)" }
$instalado = (Get-Item "$dir\folio.exe").VersionInfo.ProductVersion
if ($instalado -ne $version) { Falla "en $dir hay folio.exe $instalado, no $version" }
$status = & "$dir\folio-meeting-worker.exe" --status
if ($status -notmatch '"gpu_backend":"vulkan"') { Write-Warning "el trabajador de reuniones no dice Vulkan: $status" }
$llm = & "$dir\folio-llm-worker.exe" --status
if ($llm -notmatch '"server_ok":true') { Write-Warning "el motor de Quill no arranca llama-server: $llm" }
Write-Host "Instalada en $dir ($instalado); trabajador y motor de Quill responden." -ForegroundColor Green

if ($Abrir) { Start-Process "$dir\folio.exe" }
Write-Host "`nListo en $([int]$reloj.Elapsed.TotalMinutes) min."
