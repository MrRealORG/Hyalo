#!/usr/bin/env bash
# Danger OS - cross-compile from Linux (mingw-w64 + rustup target x86_64-pc-windows-gnu).
#   Debian/Ubuntu: apt install g++-mingw-w64-x86-64-posix gcc-mingw-w64-x86-64-posix zip
#                  rustup target add x86_64-pc-windows-gnu
# Outputs: dist/DangerOS-v1.0-win-x64.zip, dist/DangerOS-v1.0-source.zip (Danger Files is built on Windows by build.ps1 / CI)
# Optional:  ./build.sh screens   also renders the settings window to dist/screens/*.png
set -euo pipefail
VER=1.0
ROOT="$(cd "$(dirname "$0")" && pwd)"
BUILD="${BUILD_DIR:-$ROOT/build}"
TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
OUT="$ROOT/dist/DangerOS-v$VER-win-x64"
[ -x "$HOME/.cargo/bin/cargo" ] && export PATH="$HOME/.cargo/bin:$PATH"

# 1. danger_glass.dll (C++20, MinHook, fully static runtime so nothing extra loads into Explorer).
#    glass/CMakeLists.txt does the same for MSVC (see build.ps1).
CC=x86_64-w64-mingw32-gcc-posix
CXX=x86_64-w64-mingw32-g++-posix
MH="$ROOT/glass/third_party/minhook"
G="$BUILD/glass"
mkdir -p "$G"
for f in buffer hook trampoline hde/hde64; do
  $CC -O2 -c "$MH/src/$f.c" -I"$MH/include" -o "$G/mh_$(basename $f).o"
done
$CXX -std=c++20 -O2 -Wall -Wextra -fno-exceptions -fno-rtti -fno-strict-aliasing \
  -DUNICODE -D_UNICODE -DWIN32_LEAN_AND_MEAN -DNOMINMAX -D_WIN32_WINNT=0x0A00 -DWINVER=0x0A00 -DNTDDI_VERSION=0x0A000006 \
  -I"$ROOT/shared" -I"$MH/include" -shared -o "$G/danger_glass.dll" "$ROOT/glass/src/danger_glass.cpp" "$G"/mh_*.o \
  -luser32 -lgdi32 -luxtheme -ldwmapi -ladvapi32 \
  -static -static-libgcc -static-libstdc++ -s -Wl,--dynamicbase -Wl,--nxcompat -Wl,--high-entropy-va

# 2. DangerOS.exe (tray daemon + settings window; the UI crate lives in daemon/ui) and
#    DangerOS-Dock.exe (v0.6 dock + glass taskbar, dock/).
(cd "$ROOT" && CARGO_TARGET_DIR="$TARGET_DIR" cargo build --release --target x86_64-pc-windows-gnu -p danger-os -p danger-dock --bin DangerOS --bin DangerOS-Dock)

# 3. DangerOS-Widgets.exe (built by its own script when present).
if [ -x "$ROOT/widgets/build.sh" ]; then
  "$ROOT/widgets/build.sh" || echo "WARNING: widgets/build.sh failed; packaging without a fresh DangerOS-Widgets.exe"
fi

# 4. Package.
rm -rf "$OUT" && mkdir -p "$OUT"
cp "$G/danger_glass.dll" "$TARGET_DIR/x86_64-pc-windows-gnu/release/DangerOS.exe" "$TARGET_DIR/x86_64-pc-windows-gnu/release/DangerOS-Dock.exe" "$OUT/"
WEXE=""
for c in "$ROOT/widgets/out/DangerOS-Widgets.exe" "$ROOT/widgets/target/x86_64-pc-windows-gnu/release/DangerOS-Widgets.exe"; do
  if [ -f "$c" ]; then WEXE="$c"; break; fi
done
if [ -n "$WEXE" ]; then cp "$WEXE" "$OUT/"; echo "included $(basename "$WEXE")"; else echo "NOTE: DangerOS-Widgets.exe not found; zip has no widgets engine"; fi
cp "$ROOT/README.md" "$ROOT/LICENSE" "$ROOT/THIRD_PARTY_NOTICES.md" "$ROOT/config.example.toml" "$ROOT"/scripts/*.cmd "$OUT/"
(cd "$OUT" && rm -f "../DangerOS-v$VER-win-x64.zip" && zip -q -9 "../DangerOS-v$VER-win-x64.zip" *)

# 5. Source zip (no build outputs).
(cd "$ROOT" && rm -f "dist/DangerOS-v$VER-source.zip" && zip -q -9 -r "dist/DangerOS-v$VER-source.zip" . \
  -x 'dist/*' 'build/*' 'target/*' '.git/*' 'widgets/target/*' 'widgets/out/*')

# 6. Optional screenshots of the settings window (rendered on the CPU, any OS).
if [ "${1:-}" = "screens" ]; then
  (cd "$ROOT" && CARGO_TARGET_DIR="$TARGET_DIR" cargo build --release -p danger-ui --example preview --features png)
  mkdir -p "$ROOT/dist/screens"
  # Widget previews (same drawing code as DangerOS-Widgets.exe, rasterised with tiny-skia).
  (cd "$ROOT/widgets" && cargo build --release --bin widgets-preview)
  "$ROOT/widgets/target/release/widgets-preview" "$ROOT/dist/screens" "$ROOT/widgets/preview/fonts"
  # v0.6: the dock (writes its stand-in app icons for the settings preview), the settings
  # window on every page, and the Explorer look concepts.
  (cd "$ROOT" && CARGO_TARGET_DIR="$TARGET_DIR" cargo build --release -p danger-dock --bin dock-preview --features png)
  (cd "$ROOT" && CARGO_TARGET_DIR="$TARGET_DIR" cargo build --release -p danger-ui --example explorer_concept --features png)
  mkdir -p "$ROOT/dist/screens/dock-icons"
  "$TARGET_DIR/release/dock-preview" "$ROOT/dist/screens" "$ROOT/dist/screens/dock-icons"
  "$TARGET_DIR/release/examples/preview" "$ROOT/dist/screens" "${2:-}" 1.5 "$ROOT/dist/screens/gallery" "$ROOT/dist/screens/dock-icons"
  "$TARGET_DIR/release/examples/explorer_concept" "$ROOT/dist/screens" ${3:-}
fi
echo "Done: dist/DangerOS-v$VER-win-x64.zip and dist/DangerOS-v$VER-source.zip"
