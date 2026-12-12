# Hyalo v0.6 - native Windows build (MSVC + Rust).
# Requirements: Visual Studio 2022 Build Tools ("Desktop development with C++", includes CMake),
#               Rust (rustup, stable, x86_64-pc-windows-msvc).
# Usage (from a normal PowerShell; the script finds VS itself):
#   powershell -ExecutionPolicy Bypass -File .\build.ps1
$ErrorActionPreference = 'Stop'
$root = $PSScriptRoot
$out  = Join-Path $root 'dist\Hyalo-v0.6-win-x64'

# 1. C++ glass DLL (CMake + MSVC, x64, static CRT)
$build = Join-Path $root 'build\glass'
cmake -S (Join-Path $root 'glass') -B $build -G "Visual Studio 17 2022" -A x64
if ($LASTEXITCODE) { throw 'CMake configure failed' }
cmake --build $build --config Release
if ($LASTEXITCODE) { throw 'hyalo_glass.dll build failed' }

# 2. Rust daemon
Push-Location $root
cargo build --release --target x86_64-pc-windows-msvc -p hyalo -p hyalo-dock --bin hyalo --bin hyalo-dock
if ($LASTEXITCODE) { Pop-Location; throw 'hyalo.exe / hyalo-dock.exe build failed' }
Pop-Location

# 3. Package
if (Test-Path $out) { Remove-Item $out -Recurse -Force }
New-Item -ItemType Directory -Force $out | Out-Null
Copy-Item (Join-Path $build 'Release\hyalo_glass.dll') $out
Copy-Item (Join-Path $root 'target\x86_64-pc-windows-msvc\release\hyalo.exe') $out
Copy-Item (Join-Path $root 'target\x86_64-pc-windows-msvc\release\hyalo-dock.exe') $out
Copy-Item (Join-Path $root 'README.md'), (Join-Path $root 'LICENSE'), (Join-Path $root 'THIRD_PARTY_NOTICES.md'), (Join-Path $root 'config.example.toml') $out
Copy-Item (Join-Path $root 'scripts\*.cmd') $out
$w = Join-Path $root 'widgets\out\hyalo-widgets.exe'
if (Test-Path $w) { Copy-Item $w $out }
Compress-Archive -Path "$out\*" -DestinationPath (Join-Path $root 'dist\Hyalo-v0.6-win-x64.zip') -Force
Write-Host "Done: dist\Hyalo-v0.6-win-x64.zip"
