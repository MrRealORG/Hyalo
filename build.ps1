# Danger OS - native Windows build (MSVC + Rust).
# Requirements: Visual Studio 2022 Build Tools ("Desktop development with C++", includes CMake),
#               Rust (rustup, stable, x86_64-pc-windows-msvc), Git (Danger Files fetches two git dependencies).
# Usage (from a normal PowerShell; CMake finds Visual Studio itself):
#   powershell -ExecutionPolicy Bypass -File .\build.ps1            # whole suite
#   powershell -ExecutionPolicy Bypass -File .\build.ps1 -NoFiles   # without Danger Files (much faster)
param([switch]$NoFiles)
$ErrorActionPreference = 'Stop'
$root = $PSScriptRoot
$ver  = '1.0'
$out  = Join-Path $root "dist\DangerOS-v$ver-win-x64"

# 1. C++ glass DLL (CMake + MSVC, x64, static CRT)
$build = Join-Path $root 'build\glass'
cmake -S (Join-Path $root 'glass') -B $build -A x64
if ($LASTEXITCODE) { throw 'CMake configure failed' }
cmake --build $build --config Release
if ($LASTEXITCODE) { throw 'danger_glass.dll build failed' }

# 2. DangerOS.exe (tray + settings + Optimize) and DangerOS-Dock.exe
Push-Location $root
cargo build --release -p danger-os -p danger-dock --bin DangerOS --bin DangerOS-Dock
if ($LASTEXITCODE) { Pop-Location; throw 'DangerOS.exe / DangerOS-Dock.exe build failed' }
Pop-Location

# 3. DangerOS-Widgets.exe (own workspace)
Push-Location (Join-Path $root 'widgets')
cargo build --release --bin DangerOS-Widgets
if ($LASTEXITCODE) { Pop-Location; throw 'DangerOS-Widgets.exe build failed' }
Pop-Location

# 4. Danger Files (own workspace)
if (-not $NoFiles) {
  Push-Location (Join-Path $root 'apps\files')
  cargo build --profile ci -p rf-app -p rf-dialog -p rf-shellguard -p rf-elevate -p rf-launcher
  if ($LASTEXITCODE) { Pop-Location; throw 'Danger Files build failed' }
  Pop-Location
}

# 5. Package
if (Test-Path $out) { Remove-Item $out -Recurse -Force }
New-Item -ItemType Directory -Force $out | Out-Null
Copy-Item (Join-Path $build 'Release\danger_glass.dll') $out
Copy-Item (Join-Path $root 'target\release\DangerOS.exe') $out
Copy-Item (Join-Path $root 'target\release\DangerOS-Dock.exe') $out
Copy-Item (Join-Path $root 'widgets\target\release\DangerOS-Widgets.exe') $out
Copy-Item (Join-Path $root 'README.md'), (Join-Path $root 'LICENSE'), (Join-Path $root 'THIRD_PARTY_NOTICES.md'), (Join-Path $root 'config.example.toml') $out
Copy-Item (Join-Path $root 'scripts\*.cmd') $out
if (-not $NoFiles) {
  $f = Join-Path $out 'files'
  New-Item -ItemType Directory -Force $f | Out-Null
  $t = Join-Path $root 'apps\files\target\ci'
  foreach ($n in 'dangerfiles.exe','directlook.exe','dangerfiles-shellguard.exe','dangerfiles-elevated.exe','dangerfiles-launcher.exe','dangerfiles_dialog.dll') {
    Copy-Item (Join-Path $t $n) $f
  }
  Copy-Item (Join-Path $root 'apps\files\LICENSE') (Join-Path $f 'LICENSE-DangerFiles.txt')
}
Compress-Archive -Path "$out\*" -DestinationPath (Join-Path $root "dist\DangerOS-v$ver-win-x64.zip") -Force
Write-Host "Done: dist\DangerOS-v$ver-win-x64.zip"
