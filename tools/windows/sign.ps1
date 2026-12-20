# Signs Windows files with Authenticode (docs/FIRMA.md). The release workflow calls it for folio.exe, the
# meeting worker and its DLLs, then for folio-setup.exe (before packing) and for the packed installer
# (folio-setup.exe + payload). uninstall.exe is that same program, copied at install time.
#   pwsh -NoProfile -File tools\windows\sign.ps1 <file> [<file> ...]
# Which method depends on the secrets present (both absent: it says so and signs nothing, exit 0):
#   - A certificate file: WINDOWS_CERT_PFX (the .pfx, base64) and WINDOWS_CERT_PASSWORD.
#     signtool sign /fd SHA256 /tr <RFC 3161 timestamp> /td SHA256 /f cert.pfx /p ... file
#     https://learn.microsoft.com/en-us/windows/win32/seccrypto/signtool
#   - Azure Artifact Signing (formerly Trusted Signing): AZURE_TENANT_ID, AZURE_CLIENT_ID,
#     AZURE_CLIENT_SECRET (an app registration with the «Certificate Profile Signer» role) and
#     ARTIFACT_SIGNING_ENDPOINT, ARTIFACT_SIGNING_ACCOUNT, ARTIFACT_SIGNING_PROFILE.
#     signtool sign /fd SHA256 /tr http://timestamp.acs.microsoft.com /td SHA256 /dlib Azure.CodeSigning.Dlib.dll /dmdf metadata.json file
#     https://learn.microsoft.com/en-us/azure/artifact-signing/how-to-signing-integrations
$ErrorActionPreference = "Stop"
$files = @($args)
if ($files.Count -eq 0) { Write-Error "usage: sign.ps1 <file> [<file> ...]"; exit 2 }

$pfx = $env:WINDOWS_CERT_PFX
$azure = $env:AZURE_CLIENT_SECRET -and $env:ARTIFACT_SIGNING_ENDPOINT
if (-not $pfx -and -not $azure) {
    Write-Host "No signing secret (WINDOWS_CERT_PFX or Azure Artifact Signing): not signing $($files -join ', ')."
    exit 0
}

# signtool.exe from the newest Windows SDK (Artifact Signing needs 10.0.2261.755 or later).
$kit = "${env:ProgramFiles(x86)}\Windows Kits\10\bin"
$signtool = Get-ChildItem "$kit\*\x64\signtool.exe" | Sort-Object FullName -Descending | Select-Object -First 1 -ExpandProperty FullName
if (-not $signtool) { Write-Error "signtool.exe not found under $kit"; exit 1 }
$work = Join-Path ([IO.Path]::GetTempPath()) "folio-sign"
New-Item -ItemType Directory -Force $work | Out-Null

if ($pfx) {
    $cert = Join-Path $work "cert.pfx"
    [IO.File]::WriteAllBytes($cert, [Convert]::FromBase64String($pfx))
    try {
        & $signtool sign /fd SHA256 /tr "http://timestamp.digicert.com" /td SHA256 /f $cert /p $env:WINDOWS_CERT_PASSWORD @files
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    } finally {
        Remove-Item $cert -Force -ErrorAction SilentlyContinue
    }
} else {
    # The signing client (dlib) from NuGet, once per machine.
    $dlib = Get-ChildItem "$work\Microsoft.ArtifactSigning.Client\bin\x64\Azure.CodeSigning.Dlib.dll" -ErrorAction SilentlyContinue | Select-Object -First 1 -ExpandProperty FullName
    if (-not $dlib) {
        $nuget = Join-Path $work "nuget.exe"
        Invoke-WebRequest -Uri https://dist.nuget.org/win-x86-commandline/latest/nuget.exe -OutFile $nuget
        & $nuget install Microsoft.ArtifactSigning.Client -x -OutputDirectory $work | Out-Host
        $dlib = Get-ChildItem "$work\Microsoft.ArtifactSigning.Client\bin\x64\Azure.CodeSigning.Dlib.dll" | Select-Object -First 1 -ExpandProperty FullName
    }
    $meta = Join-Path $work "metadata.json"
    # EnvironmentCredential reads AZURE_TENANT_ID, AZURE_CLIENT_ID and AZURE_CLIENT_SECRET.
    @{
        Endpoint = $env:ARTIFACT_SIGNING_ENDPOINT
        CodeSigningAccountName = $env:ARTIFACT_SIGNING_ACCOUNT
        CertificateProfileName = $env:ARTIFACT_SIGNING_PROFILE
        ExcludeCredentials = @("ManagedIdentityCredential", "WorkloadIdentityCredential", "SharedTokenCacheCredential",
            "VisualStudioCredential", "VisualStudioCodeCredential", "AzureCliCredential", "AzurePowerShellCredential",
            "AzureDeveloperCliCredential", "InteractiveBrowserCredential")
    } | ConvertTo-Json | Set-Content -Encoding utf8 $meta
    & $signtool sign /v /fd SHA256 /tr "http://timestamp.acs.microsoft.com" /td SHA256 /dlib $dlib /dmdf $meta @files
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}
& $signtool verify /pa @files
exit $LASTEXITCODE
