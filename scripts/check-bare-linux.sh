#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Starts the rustytavern of an unpacked Linux release in a plain Debian, which
# has no WebKitGTK, GTK or other window library and no list of certificate
# authorities: --version, --help, and --headless until it serves the web page.
# Needs Docker.
#
#   scripts/check-bare-linux.sh FOLDER
set -euo pipefail
folder=$(cd "$1" && pwd)

# Do not lend the container this machine's certificates: the server once
# panicked at start without any (#1101), and a loan hides that.
docker run --rm --network none -v "$folder:/app:ro" debian:13-slim bash -euc '
  cd /tmp
  if ldconfig -p | grep -E "libgtk|libwebkit"; then echo "This image has window libraries."; exit 1; fi
  if [[ -n "$(ls -A /etc/ssl/certs 2>/dev/null)" ]]; then echo "This image has a list of certificate authorities."; exit 1; fi
  /app/rustytavern --version
  /app/rustytavern --help >/dev/null
  /app/rustytavern --headless --port 8800 --data-dir /tmp/data &
  server=$!
  for _ in $(seq 60); do
    if ! kill -0 "$server" 2>/dev/null; then break; fi
    if exec 3<>/dev/tcp/127.0.0.1/8800; then
      printf "GET / HTTP/1.0\r\nHost: 127.0.0.1:8800\r\n\r\n" >&3
      if grep -qi "<!doctype html" <&3; then
        # It can still fail just after it starts to listen.
        sleep 3
        if ! kill -0 "$server"; then echo "--headless stopped after it served the web page."; exit 1; fi
        echo "--headless serves the web page without window libraries or certificate authorities."
        exit 0
      fi
      exec 3>&-
    fi 2>/dev/null
    sleep 1
  done
  echo "--headless did not serve the web page."
  exit 1
'
