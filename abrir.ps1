# Compila Folio (la app y el motor de audio) y lo abre. Si ya hay un Folio de desarrollo abierto, lo
# cierra antes: el ejecutable queda bloqueado mientras corre. Solo toca procesos de esta carpeta, nunca
# la app Flutter, que también se llama folio.exe.
#   ./abrir.ps1              compila y abre la libreta más grande
#   ./abrir.ps1 -SinMotor    no recompila el motor de audio (más rápido si no ha cambiado)
param([switch]$SinMotor)
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
# x.ps1 llama a pwsh por su nombre: que lo encuentre aunque no esté en el PATH (solo en este proceso).
if (-not (Get-Command pwsh -ErrorAction SilentlyContinue)) {
    $env:PATH = "$env:LOCALAPPDATA\Microsoft\WindowsApps;" + (Split-Path (Get-Process -Id $PID).Path) + ";$env:PATH"
}
$dir = Join-Path $PSScriptRoot 'target\debug'
$exe = Join-Path $dir 'folio.exe'

$abiertos = Get-CimInstance Win32_Process -Filter "Name='folio.exe' OR Name='folio-meeting-worker.exe'" |
    Where-Object { $_.ExecutablePath -and $_.ExecutablePath.StartsWith($dir, [StringComparison]::OrdinalIgnoreCase) }
if ($abiertos) {
    Write-Host 'Cerrando el Folio que estaba abierto (si había una grabación en curso, se podrá recuperar al abrir)...'
    $abiertos | ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }
    Start-Sleep -Seconds 2
}

Write-Host 'Compilando la app...'
& "$PSScriptRoot\x.ps1" build -p folio-app
if ($LASTEXITCODE -ne 0) { Write-Host 'La app no compila: Folio no se abre.' -ForegroundColor Red; exit 1 }

if (-not $SinMotor) {
    Write-Host 'Compilando el motor de audio...'
    & "$PSScriptRoot\x.ps1" worker
    if ($LASTEXITCODE -ne 0) { Write-Host 'El motor de audio no compila: Folio se abre, pero Reuniones puede no grabar.' -ForegroundColor Yellow }
}

Start-Process -FilePath $exe -ArgumentList '--open-largest' -WorkingDirectory $PSScriptRoot
Write-Host 'Folio abierto.' -ForegroundColor Green
