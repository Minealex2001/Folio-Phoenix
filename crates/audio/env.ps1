# Dot-source before building: . .\env.ps1   (session-only, nothing permanent)
$env:LIBCLANG_PATH = "C:\Users\aleja\AppData\Local\Packages\PythonSoftwareFoundation.Python.3.13_qbz5n2kfra8p0\LocalCache\local-packages\Python313\site-packages\clang\native"
$cm = "$env:LOCALAPPDATA\Microsoft\WinGet\Links"
if (($env:PATH -split ';') -notcontains $cm) { $env:PATH = "$cm;$env:PATH" }
$env:FOLIO_MODELS = "$env:LOCALAPPDATA\FolioDev\models"
# The cmake crate strips /O2 from CMAKE_*_FLAGS_RELEASE for MSVC (whisper.cpp then runs ~10x slower), so force it.
$env:CMAKE_C_FLAGS_RELEASE = "/O2 /Ob2 /DNDEBUG -MD"
$env:CMAKE_CXX_FLAGS_RELEASE = "/O2 /Ob2 /DNDEBUG -MD /EHsc"
$env:GGML_NATIVE = "OFF"; $env:GGML_AVX = "ON"; $env:GGML_AVX2 = "ON"; $env:GGML_FMA = "ON"; $env:GGML_F16C = "ON"; $env:GGML_AVX512 = "OFF"
# Vulkan SDK (build-time only: headers + glslc). Not needed on end-user machines.
if (Test-Path "C:\VulkanSDK\1.4.363.0") { $env:VULKAN_SDK = "C:\VulkanSDK\1.4.363.0"; $env:PATH = "$env:VULKAN_SDK\Bin;$env:PATH" }
