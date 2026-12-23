# La imagen de Docker de Folio Cloud, hecha en este PC y lista para llevarla a otro equipo (un NAS).
#   pwsh -NoProfile -File tools\windows\cloud-image.ps1 [-Salida <carpeta>] [-Plataforma linux/arm64]
# Deja en target\folio-cloud-nas: folio-cloud.tar (la imagen) y lo que hay que poner al lado para arrancarla.
# Hace falta Docker Desktop abierto. No sube nada a ningún sitio.
param(
    [string]$Salida,
    [string]$Plataforma = 'linux/amd64'
)
$ErrorActionPreference = 'Stop'
$root = Split-Path (Split-Path $PSScriptRoot -Parent) -Parent
$docker = Join-Path (Join-Path $root 'deploy') 'docker'
if (-not $Salida) { $Salida = Join-Path (Join-Path $root 'target') 'folio-cloud-nas' }

if (-not (Get-Command docker -ErrorAction SilentlyContinue)) {
    throw 'No encuentro Docker. Instala Docker Desktop: https://docs.docker.com/desktop/setup/install/windows-install/'
}
$os = docker version --format '{{.Server.Os}}'
if ($LASTEXITCODE -ne 0) { throw 'Docker no responde. Abre Docker Desktop y espera a que termine de arrancar.' }
if ($os -ne 'linux') { throw 'Docker está en modo Windows. En su icono de la bandeja: «Switch to Linux containers…».' }

New-Item -ItemType Directory -Force $Salida | Out-Null
$Salida = (Resolve-Path $Salida).Path
$tar = Join-Path $Salida 'folio-cloud.tar'
$tmp = "$tar.parte"

Write-Host "Creando la imagen ($Plataforma). La primera vez tarda bastante."
# Sin «provenance»: así el .tar lleva una sola imagen y lo abre cualquier versión de Docker.
docker build --platform $Plataforma --provenance=false -f (Join-Path $docker 'Dockerfile') -t folio-cloud:latest $root
if ($LASTEXITCODE -ne 0) { throw 'No se ha podido crear la imagen. El motivo está justo encima.' }

Write-Host 'Guardándola en un fichero…'
docker save -o $tmp folio-cloud:latest
if ($LASTEXITCODE -ne 0) {
    Remove-Item $tmp -ErrorAction SilentlyContinue
    throw 'No se ha podido guardar la imagen.'
}
Move-Item -Force $tmp $tar

# compose.yml sin la parte de compilar: en el otro equipo no está el código, solo la imagen importada.
$yml = [IO.File]::ReadAllText((Join-Path $docker 'compose.yml')) -replace "`r`n", "`n"
$build = "    build:`n      context: ../..`n      dockerfile: deploy/docker/Dockerfile`n    image: folio-cloud`n"
if (-not $yml.Contains($build)) { throw 'deploy/docker/compose.yml ha cambiado: hay que actualizar este guion.' }
$yml = $yml.Replace($build, "    image: folio-cloud:latest`n    pull_policy: never`n")
[IO.File]::WriteAllText((Join-Path $Salida 'compose.yml'), $yml)
foreach ($f in 'Caddyfile', '.env.example', 'compose.dev.yml', 'dev.caddy') {
    $text = [IO.File]::ReadAllText((Join-Path $docker $f)) -replace "`r`n", "`n"
    [IO.File]::WriteAllText((Join-Path $Salida $f), $text)
}

Copy-Item (Join-Path $PSScriptRoot 'cloud-panel.ps1') $Salida

# El servidor para casa: el mismo fichero que usa todo el mundo, con la imagen importada.
$own = [IO.File]::ReadAllText((Join-Path (Join-Path (Join-Path $root 'deploy') 'propio') 'compose.yml')) -replace "`r`n", "`n"
$from = "    image: ghcr.io/minealex2001/folio-cloud:latest`n    pull_policy: always # Para actualizar: parar y arrancar.`n"
if (-not $own.Contains($from)) { throw 'deploy/propio/compose.yml ha cambiado: hay que actualizar este guion.' }
$dir = Join-Path $Salida 'propio'
New-Item -ItemType Directory -Force $dir | Out-Null
[IO.File]::WriteAllText((Join-Path $dir 'compose.yml'), $own.Replace($from, "    image: folio-cloud:latest`n    pull_policy: never`n"))

$mb = [math]::Round((Get-Item $tar).Length / 1MB, 1)
Write-Host ''
Write-Host "Listo: $Salida"
Write-Host "  folio-cloud.tar  $mb MB  SHA-256 $((Get-FileHash $tar -Algorithm SHA256).Hash.ToLower())"
Write-Host 'Copia la carpeta entera al NAS y sigue tu guía.'
