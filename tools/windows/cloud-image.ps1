# La imagen de Docker de Folio Cloud, hecha en este PC y lista para llevarla a otro equipo (un NAS).
#   pwsh -NoProfile -File tools\windows\cloud-image.ps1 [-Salida <carpeta>] [-Plataforma linux/arm64]
# Deja en target\folio-cloud-nas: folio-cloud.tar (la imagen) y los dos compose para pegar, el de casa y el público.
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

# Así se sabe en el panel y en Ajustes qué lleva puesto: <versión>-nightly.<hora del último commit, UTC>+<commit>.
$ws = [regex]::Match([IO.File]::ReadAllText((Join-Path $root 'Cargo.toml')), '(?m)^version\s*=\s*"([^"]+)"').Groups[1].Value
$cuando = git -C $root log -1 --format=%ct
$commit = git -C $root rev-parse --short=7 HEAD
if (-not $ws -or -not $cuando -or -not $commit) { throw 'No encuentro la versión: ejecútalo desde el repositorio, con git instalado.' }
$version = "$ws-nightly.$([DateTimeOffset]::FromUnixTimeSeconds([long]$cuando).UtcDateTime.ToString('yyyyMMddHHmm'))+$commit"

Write-Host "Creando la imagen ($Plataforma), versión $version. La primera vez tarda bastante."
# Sin «provenance»: así el .tar lleva una sola imagen y lo abre cualquier versión de Docker.
docker build --platform $Plataforma --provenance=false --build-arg "FOLIO_VERSION=$version" -f (Join-Path $docker 'Dockerfile') -t folio-cloud:latest $root
if ($LASTEXITCODE -ne 0) { throw 'No se ha podido crear la imagen. El motivo está justo encima.' }

docker build --platform $Plataforma --provenance=false --build-arg "FOLIO_VERSION=$version" --target public -f (Join-Path $docker 'Dockerfile') -t folio-cloud:publico $root
if ($LASTEXITCODE -ne 0) { throw 'No se ha podido crear la imagen del servidor público. El motivo está justo encima.' }

Write-Host 'Guardándola en un fichero…'
docker save -o $tmp folio-cloud:latest folio-cloud:publico
if ($LASTEXITCODE -ne 0) {
    Remove-Item $tmp -ErrorAction SilentlyContinue
    throw 'No se ha podido guardar la imagen.'
}
Move-Item -Force $tmp $tar

# Un compose por servidor, los dos para pegar tal cual: solo cambia la imagen, que en el otro equipo es la importada.
$yml = [IO.File]::ReadAllText((Join-Path (Join-Path (Join-Path $root 'deploy') 'propio') 'compose.yml')) -replace "`r`n", "`n"
$from = "    image: ghcr.io/minealex2001/folio-cloud:nightly`n    pull_policy: always # Para actualizar: parar y arrancar.`n"
if (-not $yml.Contains($from)) { throw 'deploy/propio/compose.yml ha cambiado: hay que actualizar este guion.' }
foreach ($k in @{ propio = 'latest'; publico = 'publico' }.GetEnumerator()) {
    $dir = Join-Path $Salida $k.Key
    New-Item -ItemType Directory -Force $dir | Out-Null
    [IO.File]::WriteAllText((Join-Path $dir 'compose.yml'), $yml.Replace($from, "    image: folio-cloud:$($k.Value)`n    pull_policy: never`n"))
}

$mb = [math]::Round((Get-Item $tar).Length / 1MB, 1)
Write-Host ''
Write-Host "Listo: $Salida"
Write-Host "  versión              $version  (la dice https://<tu servidor>/status)"
Write-Host "  folio-cloud.tar      $mb MB  SHA-256 $((Get-FileHash $tar -Algorithm SHA256).Hash.ToLower())"
Write-Host '  propio\compose.yml   tu servidor de casa'
Write-Host '  publico\compose.yml  el servidor público de Folio'
Write-Host 'En el NAS: importa el .tar, pega el compose que quieras y abre http://<la dirección del NAS>:23651'
