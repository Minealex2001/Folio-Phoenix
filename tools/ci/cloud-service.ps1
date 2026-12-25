# The server without Docker, tried on this Windows: tools/ci/cloud-service.ps1 <folder with folio-cloud.exe>. It installs a
# real service, so it is only for a machine that is thrown away (CI), whose user is an administrator.
param([Parameter(Mandatory)][string]$Dir)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
if ($env:CI -ne 'true') { throw 'only in CI: it installs a service' }
$exe = Join-Path (Resolve-Path $Dir) 'folio-cloud.exe'
$installed = "$env:ProgramFiles\Folio Cloud\folio-cloud.exe"
$copies = 'C:\Copias de Folio'
$panel = 'http://127.0.0.1:23651'
$s = $null
function Call($method, $path, $body) {
  $p = @{ Method = $method; Uri = "$panel$path"; Headers = @{ Origin = $panel }; ContentType = 'application/json'; MaximumRetryCount = 10; RetryIntervalSec = 1 }
  if ($body) { $p.Body = ($body | ConvertTo-Json -Compress) }
  if ($script:s) { $p.WebSession = $script:s } else { $p.SessionVariable = 'new' }
  $r = Invoke-RestMethod @p
  if (-not $script:s) { $script:s = $new }
  $r
}
function Need($ok, $what) { if (-not $ok) { throw $what } }
try {
  '- installed, it answers, starts with the computer and has an account of its own'
  & $exe install --backup-dir $copies
  $svc = Get-CimInstance Win32_Service -Filter "Name='FolioCloud'"
  Need ($svc.State -eq 'Running' -and $svc.StartMode -eq 'Auto') 'it is not running'
  Need ($svc.StartName -eq 'NT SERVICE\FolioCloud') "it runs as $($svc.StartName)"
  Need (Call GET '/api/state').service 'the panel does not know that it is a service'
  $pw = [Convert]::ToHexString([Security.Cryptography.RandomNumberGenerator]::GetBytes(12))
  $null = Call POST '/api/own/password' @{ password = $pw }
  Need (Call GET '/api/own').backup.folder 'no folder for the backups'
  $null = Call POST '/api/own/finish' @{}
  $null = Call POST '/api/backups' @{}
  foreach ($i in 1..40) { if (Get-ChildItem $copies -Recurse -File) { break }; Start-Sleep -Milliseconds 500 }
  Need (Get-ChildItem $copies -Recurse -File) 'no backup was made'

  '- what it keeps is for nobody else'
  $who = (Get-Acl "$env:ProgramData\Folio Cloud\data").Access.IdentityReference.Value
  Need ($who -contains 'NT SERVICE\FolioCloud' -and -not ($who -match 'Users$|Everyone')) "open to: $($who -join ', ')"

  '- installed again it is updated, and remembers its folders'
  & $exe install
  $s = $null; $null = Call POST '/api/own/login' @{ password = $pw }
  Need ((Get-CimInstance Win32_Service -Filter "Name='FolioCloud'").PathName.Contains($copies)) 'it forgot the folder'

  '- a forgotten password'
  $again = & $installed home password
  $s = $null; $null = Call POST '/api/own/login' @{ password = $again }

  '- uninstalled, what it keeps stays'
  & $exe uninstall
  Need (-not (Get-Service FolioCloud -ErrorAction SilentlyContinue)) 'the service is still there'
  Need (Test-Path "$env:ProgramData\Folio Cloud\data\folio-cloud.db") 'the data went'
  'ok'
} catch {
  Get-ChildItem "$env:ProgramData\Folio Cloud\data\logs" -ErrorAction SilentlyContinue | Get-Content -Tail 40
  Get-WinEvent -LogName System -MaxEvents 15 | Where-Object ProviderName -match 'Service Control' | Format-List TimeCreated, Message
  throw
}
