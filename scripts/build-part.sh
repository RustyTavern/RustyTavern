#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Builds one part of a release archive and puts its programs in FOLDER:
#
#   server   rustytavern, with the web UI built into it, and on Linux also
#            rustytavern-webview, and THIRD-PARTY-LICENSES.txt. Needs Node.js and npm for the web UI
#   servo    rustytavern-servo, and on Windows also libEGL.dll and
#            libGLESv2.dll, which draw its window through Direct3D
#
#   scripts/build-part.sh PART FOLDER [target-triple]
#
# The two share no compiled output, so the release workflow builds them on
# separate runners. scripts/package.sh packs them.
set -euo pipefail

part=$1
mkdir -p "$2"
out=$(cd "$2" && pwd)
target=${3:-}
cd "$(dirname "$0")/.."

# macOS has bash 3.2, which calls an empty array unbound: hence the + below.
target_args=()
triple="${target:-$(rustc -vV | sed -n 's/^host: //p')}"
if [[ -n "$target" ]]; then target_args=(--target "$target"); fi
built="${target:+$target/}release"
exe=""
[[ "$triple" == *windows* ]] && exe=".exe"

case "$part" in
  server)
    # The server embeds web/dist at compile time; without it the binary only
    # serves a "web UI not built" page.
    npm --prefix web ci
    npm --prefix web run build
    cargo build --release --locked -p rt-server ${target_args[@]+"${target_args[@]}"}
    cp "target/$built/rustytavern$exe" "$out/"
    # The web client's libraries ask for their license texts to go with copies.
    cp web/dist/THIRD-PARTY-LICENSES.txt "$out/"
    if [[ "$triple" == *linux* ]]; then
      cargo build --release --locked -p rt-webview-host ${target_args[@]+"${target_args[@]}"}
      cp "target/$built/rustytavern-webview" "$out/"
    fi
    ;;
  servo)
    cargo build --release --locked --manifest-path crates/rt-servo-host/Cargo.toml \
      --target-dir target/servo-host ${target_args[@]+"${target_args[@]}"}
    cp "target/servo-host/$built/rustytavern-servo$exe" "$out/"
    if [[ "$triple" == *windows* ]]; then
      # mozangle's build leaves them in a folder with a hash in its name. A target
      # folder that is kept can hold several: the newest is the one just built.
      egl=$(find "target/servo-host/$built/build" -path '*mozangle*' -name libEGL.dll -print0 | xargs -0 -r ls -t | head -n 1)
      cp "$egl" "$(dirname "$egl")/libGLESv2.dll" "$out/"
    fi
    ;;
  *) echo "scripts/build-part.sh server|servo FOLDER [target-triple]" >&2; exit 2 ;;
esac
