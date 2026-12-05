# Builds a static llama-server.exe from the Olala llama.cpp fork and copies it
# next to the Tauri app as a sidecar binary.
#
# Usage:
#   .\scripts\build-llama.ps1 -LlamaRepo C:\src\llama.cpp-olala
#
# Requires: Visual Studio 2022 (Desktop C++), CMake, Rust, Node.js.

param(
    [string]$LlamaRepo = $env:LLAMA_REPO,
    [string]$BuildDir = "",
    [string]$Target = "",
    [int]$Jobs = 0,
    [string]$ExtraCmakeArgs = $env:LLAMA_CMAKE_ARGS
)

$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot

if (-not $LlamaRepo) {
    $candidates = @(
        (Join-Path $Root "..\llama.cpp-olala"),
        (Join-Path $Root "..\brl\llama.cpp-olala"),
        (Join-Path $env:USERPROFILE "Documents\git\brl\llama.cpp-olala")
    )
    foreach ($candidate in $candidates) {
        if (Test-Path (Join-Path $candidate "CMakeLists.txt")) {
            $LlamaRepo = $candidate
            break
        }
    }
}

if (-not $LlamaRepo -or -not (Test-Path (Join-Path $LlamaRepo "CMakeLists.txt"))) {
    throw "LLAMA_REPO ne pointe pas vers un checkout de llama.cpp (Olala). Utilise -LlamaRepo C:\src\llama.cpp-olala"
}

if (-not $BuildDir) { $BuildDir = Join-Path $LlamaRepo "build-agion" }
if (-not $Target) {
    $Target = (& rustc -vV | Select-String '^host: ').ToString().Replace('host: ', '').Trim()
}
if ($Jobs -le 0) { $Jobs = [Environment]::ProcessorCount }

$OutDir = Join-Path $Root "src-tauri\binaries"
$Out = Join-Path $OutDir "llama-server-$Target.exe"
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null

$CmakeArgs = @(
    "-S", $LlamaRepo,
    "-B", $BuildDir,
    "-DCMAKE_BUILD_TYPE=Release",
    "-DBUILD_SHARED_LIBS=OFF",
    "-DLLAMA_CURL=OFF",
    "-DLLAMA_OPENSSL=OFF",
    "-DLLAMA_BUILD_TESTS=OFF",
    "-DLLAMA_BUILD_EXAMPLES=OFF",
    "-DLLAMA_BUILD_TOOLS=ON",
    "-DLLAMA_BUILD_SERVER=ON",
    "-DLLAMA_BUILD_UI=OFF",
    "-DLLAMA_USE_PREBUILT_UI=OFF",
    "-DGGML_METAL=OFF",
    "-DGGML_NATIVE=OFF",
    # Static CRT and no OpenMP: the sidecar must start without the VC++ redistributable (vcruntime140/vcomp140).
    "-DCMAKE_MSVC_RUNTIME_LIBRARY=MultiThreaded",
    "-DGGML_OPENMP=OFF"
)
if ($ExtraCmakeArgs) {
    $CmakeArgs += $ExtraCmakeArgs.Split(" ", [System.StringSplitOptions]::RemoveEmptyEntries)
}

Write-Host "==> Configuration de llama.cpp ($LlamaRepo)" -ForegroundColor Cyan
& cmake @CmakeArgs
if ($LASTEXITCODE -ne 0) { throw "cmake a échoué" }

# Upstream validates a web UI even with BUILD_UI=OFF; Agion has its own UI.
$Dist = Join-Path $BuildDir "tools\ui\dist"
New-Item -ItemType Directory -Force -Path $Dist | Out-Null
foreach ($file in @("index.html", "manifest.webmanifest", "sw.js", "build.json", "version.json", "bundle.agion.js", "bundle.agion.css", "workbox.agion.js")) {
    $path = Join-Path $Dist $file
    if (-not (Test-Path $path)) {
        Set-Content -Path $path -Value "/* Agion: embedded llama.cpp web UI disabled */" -NoNewline
    }
}

Write-Host "==> Compilation de llama-server ($Jobs jobs)" -ForegroundColor Cyan
& cmake --build $BuildDir --target llama-server --config Release -j $Jobs
if ($LASTEXITCODE -ne 0) { throw "compilation de llama-server échouée" }

$Server = Join-Path $BuildDir "bin\Release\llama-server.exe"
if (-not (Test-Path $Server)) {
    $Server = Join-Path $BuildDir "bin\llama-server.exe"
}
if (-not (Test-Path $Server)) {
    throw "Binaire introuvable dans $BuildDir\bin"
}

Copy-Item $Server $Out -Force
Write-Host "==> OK : $Out" -ForegroundColor Green
Write-Host "Tu peux maintenant lancer : npm run app:build"
