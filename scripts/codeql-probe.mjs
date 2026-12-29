// SPDX-License-Identifier: AGPL-3.0-or-later
//
// Temporary, removed in the next commit. A deliberate command injection, to see
// whether a pull request still shows JavaScript alerts when Rust is not scanned.
import { exec } from "node:child_process";
import { createServer } from "node:http";

createServer((request, response) => {
  exec(`ls ${new URL(request.url, "http://localhost").searchParams.get("path")}`, (_, out) => response.end(out));
});
