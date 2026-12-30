#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Starts the rustytavern of an unpacked Linux release in a plain Debian, which
# has no WebKitGTK, GTK or other window library: --version, --help, and
# --headless until it serves the web page. Needs Docker.
#
#   scripts/check-bare-linux.sh FOLDER
set -euo pipefail
folder=$(cd "$1" && pwd)

# The slim image has no list of certificate authorities either. Every system
# that uses https has one, so it gets this machine's.
certs=$(readlink -f /etc/ssl/certs/ca-certificates.crt)
docker run --rm --network none -v "$folder:/app:ro" \
  -v "$certs:/etc/ssl/certs/ca-certificates.crt:ro" debian:13-slim bash -euc '
  cd /tmp
  if ldconfig -p | grep -E "libgtk|libwebkit"; then echo "This image has window libraries."; exit 1; fi
  /app/rustytavern --version
  /app/rustytavern --help >/dev/null
  /app/rustytavern --headless --port 8800 --data-dir /tmp/data &
  for _ in $(seq 60); do
    if exec 3<>/dev/tcp/127.0.0.1/8800; then
      printf "GET / HTTP/1.0\r\nHost: 127.0.0.1:8800\r\n\r\n" >&3
      grep -qi "<!doctype html" <&3
      echo "--headless serves the web page without window libraries."
      exit 0
    fi 2>/dev/null
    sleep 1
  done
  echo "--headless did not start."
  exit 1
'
