#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Builds one release archive: rustytavern (with the web UI built into it),
# the window programs in lib/, the license and the docs. The top folder holds
# one program, so it is clear which one to open. The window programs are
# rustytavern-servo and, on Linux, rustytavern-webview: the system webview is a
# program of its own there, so that rustytavern starts without WebKitGTK.
# Needs Node.js and npm for the web UI.
#
#   scripts/package.sh [version] [target-triple]
#
# Without a target it builds for this machine. Output goes to target/dist/, and
# the last line printed is the archive's path.
set -euo pipefail
cd "$(dirname "$0")/.."

version="${1:-$(git describe --tags --always 2>/dev/null || echo dev)}"
target="${2:-}"

# macOS has bash 3.2, which calls an empty array unbound: hence the + below.
target_args=()
host_triple="$(rustc -vV | sed -n 's/^host: //p')"
triple="${target:-$host_triple}"
if [[ -n "$target" ]]; then
  target_args=(--target "$target")
  server_dir="target/$target/release"
  servo_dir="target/servo-host/$target/release"
else
  server_dir="target/release"
  servo_dir="target/servo-host/release"
fi

# The server embeds web/dist at compile time; without it the binary only
# serves a "web UI not built" page.
npm --prefix web ci
npm --prefix web run build
cargo build --release --locked -p rt-server ${target_args[@]+"${target_args[@]}"}
if [[ "$triple" == *linux* ]]; then
  cargo build --release --locked -p rt-webview-host ${target_args[@]+"${target_args[@]}"}
fi
cargo build --release --locked --manifest-path crates/rt-servo-host/Cargo.toml \
  --target-dir target/servo-host ${target_args[@]+"${target_args[@]}"}

exe=""
[[ "$triple" == *windows* ]] && exe=".exe"

name="rustytavern-$version-$triple"
dist="target/dist"
out="$dist/$name"
rm -rf "$out"
mkdir -p "$out/docs" "$out/lib"
cp "$server_dir/rustytavern$exe" "$out/"
cp "$servo_dir/rustytavern-servo$exe" "$out/lib/"
if [[ "$triple" == *linux* ]]; then cp "$server_dir/rustytavern-webview" "$out/lib/"; fi
cp LICENSE NOTICE README.md "$out/"
cp docs/desktop.md docs/docker.md "$out/docs/"
# Windows does not come with the Visual C++ runtime, and the programs do not
# start without it.
if [[ "$triple" == *windows* ]]; then node scripts/windows-libraries.mjs add "$out"; fi

cd "$dist"
if [[ "$triple" == *windows* ]]; then
  archive="$name.zip"
  rm -f "$archive"
  powershell -NoProfile -Command "Compress-Archive -Path '$name' -DestinationPath '$archive'"
else
  archive="$name.tar.gz"
  tar czf "$archive" "$name"
fi
if command -v sha256sum >/dev/null; then
  sha256sum "$archive" > "$archive.sha256"
else
  shasum -a 256 "$archive" > "$archive.sha256"
fi
echo "$dist/$archive"
