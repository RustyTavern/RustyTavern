#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Builds one release archive: rustytavern (with the web UI built into it),
# the window programs in lib/, the license and the docs. The top folder holds
# one program, so it is clear which one to open. The window programs are
# rustytavern-servo and, on Linux, rustytavern-webview: the system webview is a
# program of its own there, so that rustytavern starts without WebKitGTK. On
# Windows, lib/ also holds the two libraries that Servo draws with.
#
#   scripts/package.sh [version] [target-triple]
#
# It builds both parts with scripts/build-part.sh. When PARTS is set, they are
# already there, in a folder each, and it only packs them: the release workflow
# builds them on separate runners.
#
# Without a target it builds for this machine. Output goes to target/dist/, and
# the last line printed is the archive's path.
set -euo pipefail
cd "$(dirname "$0")/.."

version="${1:-$(git describe --tags --always 2>/dev/null || echo dev)}"
target="${2:-}"

triple="${target:-$(rustc -vV | sed -n 's/^host: //p')}"
if [[ -z "${PARTS:-}" ]]; then
  PARTS=target/parts
  rm -rf "$PARTS"
  for part in server servo; do
    scripts/build-part.sh "$part" "$PARTS/$part" ${target:+"$target"}
  done
fi

exe=""
[[ "$triple" == *windows* ]] && exe=".exe"

name="rustytavern-$version-$triple"
dist="target/dist"
out="$dist/$name"
rm -rf "$out"
mkdir -p "$out/docs" "$out/lib"
<<<<<<< HEAD
cp "$server_dir/rustytavern$exe" "$out/"
cp "$servo_dir/rustytavern-servo$exe" "$out/lib/"
if [[ "$triple" == *linux* ]]; then cp "$server_dir/rustytavern-webview" "$out/lib/"; fi
=======
cp "$PARTS/server/rustytavern$exe" "$out/"
cp "$PARTS/servo/rustytavern-servo$exe" "$out/lib/"
if [[ "$triple" == *linux* ]]; then cp "$PARTS/server/rustytavern-webview" "$out/lib/"; fi
if [[ "$triple" == *windows* ]]; then
  cp "$PARTS/servo/libEGL.dll" "$PARTS/servo/libGLESv2.dll" crates/rt-servo-host/ANGLE-LICENSE.txt "$out/lib/"
fi
>>>>>>> merge-up/0.5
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
