# Runs cargo with the MSVC toolchain environment set up by hand
# (VsDevCmd.bat fails on this machine, and rustc does not auto-detect VS 2026).
# Usage: ./x.ps1 run -p folio-app     (any cargo arguments)
# Never fill the disk (owner, 2026-12-19: a full disk locked Windows up). A fresh worktree's first build
# takes ~25 GB, so refuse to run cargo with less than 30 GB free on this checkout's drive.
$drive = (Get-Item $PSScriptRoot).PSDrive
if ($drive.Free -lt 30GB) {
    Write-Error ("Only {0:N1} GB free on {1}: — need 30 GB. Delete finished worktrees and their target folders first (see CLAUDE.md, 'Disco')." -f ($drive.Free / 1GB), $drive.Name)
    exit 1
}
# Agent worktrees (where .git is a file, not the main checkout's folder) build with line tables only, like CI:
# about half the target size, same code; only full debugger info is lost. An explicit setting wins.
if ((Test-Path (Join-Path $PSScriptRoot ".git") -PathType Leaf) -and -not $env:CARGO_PROFILE_DEV_DEBUG) {
    $env:CARGO_PROFILE_DEV_DEBUG = "line-tables-only"
}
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

# The meeting worker (whisper.cpp): `./x.ps1 worker [cargo build args]` builds it in release and copies
# folio-meeting-worker.exe and sherpa-onnx's two DLLs next to folio.exe (target\debug and target\release
# of this checkout), where Folio looks for them. `FOLIO_WORKER_TARGET` overrides the build folder (\fmw).
# It needs CMake, libclang and, for the GPU, the Vulkan SDK (build time only), all found below if present,
# and a short target dir of its own: the Vulkan shader build fails in long paths (MSBuild FileTracker).
# `./x.ps1 run -p folio-app` builds it first when it is missing or older than its sources.
function Invoke-WorkerBuild([string[]]$extra, [string]$crate = "meeting-worker", [string]$defTgt = "\fmw") {
    $root = $PSScriptRoot
    $cm = Join-Path $env:LOCALAPPDATA "Microsoft\WinGet\Links"
    if ((Test-Path (Join-Path $cm "cmake.exe")) -and -not (Get-Command cmake -ErrorAction SilentlyContinue)) { $env:PATH = "$cm;$env:PATH" }
    if (-not $env:LIBCLANG_PATH) {
        $lc = Get-ChildItem (Join-Path $env:LOCALAPPDATA "Packages\PythonSoftwareFoundation.Python.*\LocalCache\local-packages\Python*\site-packages\clang\native\libclang.dll") -ErrorAction SilentlyContinue | Select-Object -First 1
        if (-not $lc) { $lc = Get-ChildItem "${env:ProgramFiles}\LLVM\bin\libclang.dll" -ErrorAction SilentlyContinue | Select-Object -First 1 }
        if ($lc) { $env:LIBCLANG_PATH = $lc.DirectoryName } else { $env:WHISPER_DONT_GENERATE_BINDINGS = "1" }
    }
    if (-not $env:VULKAN_SDK) {
        $vk = Get-ChildItem "C:\VulkanSDK" -Directory -ErrorAction SilentlyContinue | Sort-Object Name -Descending | Select-Object -First 1
        if ($vk) { $env:VULKAN_SDK = $vk.FullName; $env:PATH = "$($vk.FullName)\Bin;$env:PATH" }
    }
    if (-not $env:VULKAN_SDK -and -not ($extra -contains "--no-default-features")) {
        Write-Host "Vulkan SDK not found: building the worker for the processor only."
        $extra = @($extra) + "--no-default-features"
    }
    # The cmake crate drops /O2 for MSVC (whisper.cpp then runs ~10x slower); x86-64-v3 (AVX2/FMA/F16C).
    $env:CMAKE_C_FLAGS_RELEASE = "/O2 /Ob2 /DNDEBUG -MD"
    $env:CMAKE_CXX_FLAGS_RELEASE = "/O2 /Ob2 /DNDEBUG -MD /EHsc"
    $env:GGML_NATIVE = "OFF"; $env:GGML_AVX = "ON"; $env:GGML_AVX2 = "ON"; $env:GGML_FMA = "ON"; $env:GGML_F16C = "ON"; $env:GGML_AVX512 = "OFF"
    # A short folder at the root of the repository's drive (as the prototype's E:\fvk): even
    # %LOCALAPPDATA%\fmw is too long for the Vulkan shader sub-build.
    $tgt = if ($env:FOLIO_WORKER_TARGET -and $crate -eq "meeting-worker") { $env:FOLIO_WORKER_TARGET } else { Join-Path (Split-Path -Qualifier $root) $defTgt }
    New-Item -ItemType Directory -Force $tgt | Out-Null
    # `./x.ps1 worker test [args]` runs its tests (the real binary with Whisper) in the same environment
    $sub = "build"
    if (@($extra).Count -gt 0 -and $extra[0] -eq "test") { $sub = "test"; $extra = @($extra | Select-Object -Skip 1) }
    cargo $sub --release --manifest-path (Join-Path $root "crates\$crate\Cargo.toml") --target-dir $tgt @extra | Out-Host
    if ($LASTEXITCODE -ne 0 -or $sub -eq "test" -or $crate -ne "meeting-worker") { return $LASTEXITCODE }
    foreach ($p in "debug", "release") {
        $d = Join-Path $root "target\$p"
        New-Item -ItemType Directory -Force $d | Out-Null
        Copy-Item (Join-Path $tgt "release\folio-meeting-worker.exe") $d -Force
        # speaker separation (sherpa-onnx + ONNX Runtime, delay-loaded: without them the worker still records)
        foreach ($dll in "sherpa-onnx-c-api.dll", "onnxruntime.dll") {
            $src = Join-Path $tgt "release\$dll"
            if (Test-Path $src) { Copy-Item $src $d -Force } else { Write-Warning "$dll not found: speakers will not be separated." }
        }
    }
    return 0
}

# Quill's engine: `./x.ps1 llm [cargo build args]` builds folio-llm-worker (plain Rust, release) and puts the
# official llama-server build pinned in crates\llm-worker\llama.json (Windows, Vulkan) in target\<profile>\llama,
# next to folio.exe in target\debug and target\release, where Folio looks for them (crates/llm/src/engine.rs).
# The zip comes from the llama.cpp GitHub release, is checked against its SHA-256 and cached in target\llama-cache.
if ($args.Count -gt 0 -and $args[0] -eq "llm") {
    $rest = @($args | Select-Object -Skip 1)
    $root = $PSScriptRoot
    cargo build --release -p folio-llm-worker @rest | Out-Host
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    $pin = Get-Content (Join-Path $root "crates\llm-worker\llama.json") -Raw | ConvertFrom-Json
    $asset = $pin.assets.'windows-x86_64'
    $cache = Join-Path $root "target\llama-cache"
    New-Item -ItemType Directory -Force $cache | Out-Null
    $zip = Join-Path $cache $asset.file
    if (-not (Test-Path $zip) -or (Get-FileHash $zip -Algorithm SHA256).Hash.ToLower() -ne $asset.sha256) {
        Write-Host "Downloading llama.cpp $($pin.tag) ($($asset.file), $([math]::Round($asset.bytes / 1MB)) MB) from GitHub..."
        Invoke-WebRequest -Uri ($pin.base_url + $asset.file) -OutFile "$zip.part" -UseBasicParsing
        $got = (Get-FileHash "$zip.part" -Algorithm SHA256).Hash.ToLower()
        if ($got -ne $asset.sha256) { Remove-Item "$zip.part"; Write-Error "llama.cpp zip checksum mismatch ($got)"; exit 1 }
        Move-Item "$zip.part" $zip -Force
    }
    $tmp = Join-Path $cache "unpacked-$($pin.tag)"
    if (-not (Test-Path (Join-Path $tmp "llama-server.exe"))) {
        Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
        Expand-Archive $zip -DestinationPath $tmp -Force
    }
    foreach ($p in "debug", "release") {
        $d = Join-Path $root "target\$p"
        $l = Join-Path $d "llama"
        Remove-Item -Recurse -Force $l -ErrorAction SilentlyContinue
        New-Item -ItemType Directory -Force $l | Out-Null
        foreach ($pattern in $pin.windows_files) {
            $found = @(Get-ChildItem (Join-Path $tmp $pattern) -File -ErrorAction SilentlyContinue)
            if ($found.Count -eq 0) { Write-Error "llama.cpp $($pin.tag): $pattern not in the zip"; exit 1 }
            $found | Copy-Item -Destination $l
        }
        Copy-Item (Join-Path $root "licenses\texts\llama.cpp-LICENSE.txt") (Join-Path $l "LICENSE-llama.cpp")
        if ($p -ne "release") { Copy-Item (Join-Path $root "target\release\folio-llm-worker.exe") $d -Force }
    }
    & (Join-Path $root "target\release\folio-llm-worker.exe") --status
    exit $LASTEXITCODE
}
# Third-party licences: `./x.ps1 licenses` regenerates THIRD-PARTY-NOTICES.md, the copy embedded in the app and
# licenses/INVENTARIO.md; `./x.ps1 licenses --check` fails if they are stale or a licence is not allowed (about.toml).
# Needs cargo-about (`cargo install --locked cargo-about --features cli`, or its path in CARGO_ABOUT). The tool is
# plain Rust (tools/licenses): elsewhere, `cargo run -p folio-licenses -- [--check]`.
if ($args.Count -gt 0 -and $args[0] -eq "licenses") {
    $rest = @($args | Select-Object -Skip 1)  # an array even with one argument (a string would splat letter by letter)
    cargo run --locked -q -p folio-licenses -- @rest
    exit $LASTEXITCODE
}
if ($args.Count -gt 0 -and $args[0] -eq "worker") {
    $rest = @($args | Select-Object -Skip 1)
    exit (Invoke-WorkerBuild $rest)
}
if ($args.Count -gt 0 -and $args[0] -eq "run" -and ($args -join " ") -match "folio-app") {
    $exe = Join-Path $PSScriptRoot "target\debug\folio-meeting-worker.exe"
    $newest = Get-ChildItem (Join-Path $PSScriptRoot "crates\meeting\src"), (Join-Path $PSScriptRoot "crates\meeting-worker\src") -Recurse -File | Sort-Object LastWriteTime -Descending | Select-Object -First 1
    if (-not (Test-Path $exe) -or ($newest -and $newest.LastWriteTime -gt (Get-Item $exe).LastWriteTime)) {
        Write-Host "Building the meeting worker first (./x.ps1 worker)..."
        # in a child process, so the whisper.cpp build variables do not reach the app's build
        pwsh -NoProfile -File (Join-Path $PSScriptRoot "x.ps1") worker
        if ($LASTEXITCODE -ne 0) { Write-Warning "The meeting worker did not build: Folio runs without recording." }
    }
}
cargo @args
exit $LASTEXITCODE
