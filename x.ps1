# Runs cargo with the MSVC toolchain environment set up by hand
# (VsDevCmd.bat fails on this machine, and rustc does not auto-detect VS 2026).
# Usage: ./x.ps1 run -p folio-app     (any cargo arguments)
$vs = & "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe" -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
if (-not $vs) { Write-Error "Visual Studio C++ build tools not found"; exit 1 }
$msvc = Get-ChildItem (Join-Path $vs "VC\Tools\MSVC") | Sort-Object Name -Descending | Select-Object -First 1 -ExpandProperty FullName
$kit = "${env:ProgramFiles(x86)}\Windows Kits\10"
$sdk = Get-ChildItem (Join-Path $kit "Lib") | Sort-Object Name -Descending | Select-Object -First 1 -ExpandProperty Name
$env:PATH = "$msvc\bin\Hostx64\x64;$kit\bin\$sdk\x64;$env:PATH"
# Optional user-scope build tools: the SQLCipher engine (vendored OpenSSL) needs a native
# Windows Perl (Strawberry Perl portable) and, for the assembly speedups, NASM.
# Installed once, in user scope, under %LOCALAPPDATA%\folio-build-tools (portable zips:
# Strawberry Perl 5.42.3.1 and NASM 3.02). Session-only PATH change; nothing permanent.
$buildTools = Join-Path $env:LOCALAPPDATA "folio-build-tools"
foreach ($t in "perl\perl\bin", "nasm\nasm-3.02") {
    $tp = Join-Path $buildTools $t
    if (Test-Path $tp) { $env:PATH = "$tp;$env:PATH" }
}
$env:LIB = "$msvc\lib\x64;$kit\Lib\$sdk\ucrt\x64;$kit\Lib\$sdk\um\x64"
$env:INCLUDE = "$msvc\include;$kit\Include\$sdk\ucrt;$kit\Include\$sdk\um;$kit\Include\$sdk\shared;$kit\Include\$sdk\winrt"
$env:VCINSTALLDIR = "$vs\VC\"
$env:VCToolsInstallDir = "$msvc\"
$env:VSCMD_ARG_TGT_ARCH = "x64"
$env:WindowsSdkDir = "$kit\"
$env:WindowsSDKVersion = "$sdk\"
# gpui_renderer_d3d11's build script cannot locate the SDK itself; point it at fxc.exe.
if (-not $env:GPUI_FXC_PATH) {
    $fxc = Join-Path $kit "bin\$sdk\x64\fxc.exe"
    if (-not (Test-Path $fxc)) {
        $fxc = Get-ChildItem (Join-Path $kit "bin\*\x64\fxc.exe") -ErrorAction SilentlyContinue |
            Sort-Object FullName -Descending | Select-Object -First 1 -ExpandProperty FullName
    }
    if ($fxc) { $env:GPUI_FXC_PATH = $fxc }
}
cargo @args
exit $LASTEXITCODE
