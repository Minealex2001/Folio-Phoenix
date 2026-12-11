# Regenerate the old-notebook fixtures (crates/store/tests/fixtures/old_vaults) with the OLD
# Flutter app's own vault code, run on the plain Dart VM (Dart SDK 3.x needed; no Flutter).
#   pwsh -NoProfile -File tools/old-vault-fixtures/make.ps1 -FolioApp <FolioApp checkout> -Out <empty dir> [-Large 2000]
# The old app's sources are COPIED into a scratch folder (FolioApp is never modified); only the
# files reachable from vault_crypto.dart, vault_payload.dart and vault_payload_converters.dart.
# The one Flutter import on that path (app_logger -> package:flutter/foundation.dart) is served by
# flutter_stub. Downloads cryptography 2.9.0 (the old app's pinned version) from pub.dev.
param([Parameter(Mandatory)][string]$FolioApp, [Parameter(Mandatory)][string]$Out, [int]$Large = 0)
$ErrorActionPreference = 'Stop'
$lib = Join-Path $FolioApp 'lib'
$work = Join-Path ([IO.Path]::GetTempPath()) ("folio-oldgen-" + [guid]::NewGuid())
New-Item -ItemType Directory -Force (Join-Path $work 'lib') | Out-Null
Copy-Item -Recurse (Join-Path $PSScriptRoot '*') $work
$seen = @{}; $q = New-Object System.Collections.Queue
foreach ($s in 'data/vault_payload.dart', 'git/vault_payload_converters.dart', 'crypto/vault_crypto.dart') { $q.Enqueue((Join-Path $lib $s)) }
while ($q.Count) {
    $f = [IO.Path]::GetFullPath($q.Dequeue()); if ($seen[$f]) { continue }; $seen[$f] = 1
    foreach ($m in (Select-String -Path $f -Pattern "^(import|export|part) '([^']+)'")) {
        $u = $m.Matches[0].Groups[2].Value
        if ($u -like 'package:folio/*') { $q.Enqueue((Join-Path $lib $u.Substring(14))) }
        elseif (-not ($u -like 'package:*' -or $u -like 'dart:*')) { $q.Enqueue((Join-Path (Split-Path $f) $u)) }
    }
}
foreach ($f in $seen.Keys) {
    $rel = $f.Substring(([IO.Path]::GetFullPath($lib)).Length + 1)
    $d = Join-Path (Join-Path $work 'lib') (Split-Path $rel)
    New-Item -ItemType Directory -Force $d | Out-Null
    Copy-Item $f (Join-Path (Join-Path $work 'lib') $rel)
}
Push-Location $work
try {
    dart pub get
    if ($Large -gt 0) { dart run bin/gen.dart $Out $Large } else { dart run bin/gen.dart $Out }
} finally { Pop-Location; Remove-Item -Recurse -Force $work }
