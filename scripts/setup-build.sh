#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Prepares a GitHub runner for scripts/package.sh and scripts/check-archive.sh.
# The release workflow runs it on every system before it builds.
set -euo pipefail
cd "$(dirname "$0")/.."

# Nobody attaches a debugger to these test binaries. Without debug info they
# build faster and leave more of the runner's disk for Servo.
echo CARGO_PROFILE_DEV_DEBUG=0 >>"$GITHUB_ENV"

# The runner's default Node.js can be another version. It keeps several.
major=$(<.nvmrc)
arch=$(tr '[:upper:]' '[:lower:]' <<<"$RUNNER_ARCH")
node=$(find "$RUNNER_TOOL_CACHE/node" -mindepth 2 -maxdepth 2 -type d -path "*/$major.*/$arch" | sort -V | tail -n 1)
[[ -n "$node" ]] || { echo "::error::This runner has no Node.js $major. .nvmrc asks for it."; exit 1; }
if [[ "$RUNNER_OS" == Windows ]]; then node=$(cygpath -w "$node"); else node=$node/bin; fi
echo "$node" >>"$GITHUB_PATH"
echo "Node.js: $node"

# The system webview needs GTK and WebKitGTK; Servo needs a C/C++ toolchain
# with clang, OpenGL/EGL and X11/Wayland headers.
if [[ "$RUNNER_OS" == Linux ]]; then
  sudo apt-get update
  sudo apt-get install -y \
    libgtk-3-dev libwebkit2gtk-4.1-dev \
    clang llvm-dev libclang-dev cmake pkg-config python3 \
    libgl1-mesa-dev libgles2-mesa-dev libegl1-mesa-dev \
    libx11-dev libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev \
    libwayland-dev libfontconfig1-dev libfreetype6-dev libdbus-1-dev libudev-dev
fi
