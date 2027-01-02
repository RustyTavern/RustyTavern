#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Checks a release archive as a user would get it: what is in it, its version,
# and a few browser tests, to see that the program starts and the app loads and
# answers on this system. The release workflow runs the whole end-to-end suite
# on Linux besides.
#
#   scripts/check-archive.sh ARCHIVE VERSION FOLDER
#
# FOLDER is where ARCHIVE is already unpacked.
set -euo pipefail

name=$(basename "$1")
name=${name%.zip}
name=${name%.tar.gz}
version=$2
folder=$(cd "$3/$name" && pwd)
exe=""
if [[ "$name" == *windows* ]]; then
  exe=.exe
  # Node.js does not know Git Bash's paths.
  folder=$(cygpath -m "$folder")
fi
cd "$(dirname "$0")/.."

# One program to open at the top; the window programs are in lib.
ls -R "$folder"
[[ "$(cd "$folder" && echo rustytavern*)" == "rustytavern$exe" ]] || { echo "::error::The top folder must hold one program, rustytavern$exe"; exit 1; }
[[ -x "$folder/lib/rustytavern-servo$exe" ]] || { echo "::error::lib/rustytavern-servo$exe is missing"; exit 1; }
# It allows Microsoft's files in the Windows archive and says whose they are.
[[ -s "$folder/NOTICE" ]] || { echo "::error::NOTICE is missing"; exit 1; }
# The web client's libraries ask for their license texts to go with copies (#1325).
# Svelte is a development dependency that ships, the case a list taken from the
# lock file misses; markdown-it is one that ships as a dependency.
for lib in svelte markdown-it; do
  grep -q "^$lib [0-9]" "$folder/THIRD-PARTY-LICENSES.txt" || { echo "::error::THIRD-PARTY-LICENSES.txt has no text for $lib"; exit 1; }
done
# This runner has the Visual C++ runtime, so a program that starts here may not
# start on a new Windows (#1168).
if [[ "$name" == *windows* ]]; then node scripts/windows-libraries.mjs check "$folder"; fi
if [[ "$name" == *windows* ]]; then
  # Without them the Servo window never opens, and the system webview hides that.
  for file in libEGL.dll libGLESv2.dll; do
    [[ -f "$folder/lib/$file" ]] || { echo "::error::lib/$file is missing"; exit 1; }
  done
fi
says=$("$folder/rustytavern$exe" --version)
echo "$says"
[[ " $says " == *" $version "* ]] || { echo "::error::The archive for $version says: $says"; exit 1; }
"$folder/rustytavern$exe" --help | grep -- --webview >/dev/null

# This runner has WebKitGTK and GTK, so it cannot show that the program starts
# without them (#1094). A plain Debian has neither.
if [[ "$name" == *linux* ]]; then
  "$folder/lib/rustytavern-webview" --check || { echo "::error::lib/rustytavern-webview does not load"; exit 1; }
  scripts/check-bare-linux.sh "$folder"
fi

cd e2e
npm ci
npx playwright install --with-deps --only-shell chromium
RT_BIN="$folder/rustytavern$exe" npx playwright test shell.spec.ts chat.spec.ts --project=desktop
