#!/usr/bin/env bash
# Danger OS widgets engine - cross-compile DangerOS-Widgets.exe from Linux.
#   Debian/Ubuntu: apt install gcc-mingw-w64-x86-64-posix
#                  rustup target add x86_64-pc-windows-gnu
# Output: widgets/out/DangerOS-Widgets.exe
# Optional: `./build.sh preview` also renders reference PNGs into ../dist/screens/widgets-*.png
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
cd "$HERE"
# Sandbox toolchain locations (ignored if not present)
if [ -d /workspace/work/.rustup ] && [ -z "${RUSTUP_HOME:-}" ]; then export RUSTUP_HOME=/workspace/work/.rustup; fi
if [ -d /workspace/work/.cargo ] && [ -z "${CARGO_HOME:-}" ]; then export CARGO_HOME=/workspace/work/.cargo; fi
if ! command -v cargo >/dev/null 2>&1; then
  for d in "${RUSTUP_HOME:-$HOME/.rustup}"/toolchains/stable-*/bin "$HOME/.cargo/bin"; do
    [ -x "$d/cargo" ] && export PATH="$d:$PATH" && break
  done
fi
TARGET_DIR="${CARGO_TARGET_DIR:-$HERE/target}"
CARGO_TARGET_DIR="$TARGET_DIR" cargo build --release --target x86_64-pc-windows-gnu --bin DangerOS-Widgets
mkdir -p "$HERE/out"
cp "$TARGET_DIR/x86_64-pc-windows-gnu/release/DangerOS-Widgets.exe" "$HERE/out/"
ls -la "$HERE/out/DangerOS-Widgets.exe"
if [ "${1:-}" = "preview" ]; then
  CARGO_TARGET_DIR="$TARGET_DIR" cargo build --release --bin widgets-preview
  mkdir -p "$HERE/../dist/screens"
  "$TARGET_DIR/release/widgets-preview" "$HERE/../dist/screens" "$HERE/preview/fonts"
fi
