// SPDX-License-Identifier: AGPL-3.0-or-later
// The virtual machine itself needs KVM, so only what runs without it is tested
// here: the script starts, and it refuses wrong input before any work.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

const script = fileURLToPath(new URL("vm-test-windows", import.meta.url));
const run = (...args) => spawnSync("python3", [script, ...args], { encoding: "utf8" });

test("starts, with the parts it shares with vm-test", () => {
  const { status, stdout } = run("--help");
  assert.equal(status, 0);
  assert.match(stdout, /Windows 11 virtual machine/);
});

test("refuses a file that is not a Windows archive", () => {
  const { status, stderr } = run(script);
  assert.equal(status, 2);
  assert.match(stderr, /not a Windows x86_64 release archive/);
});

test("needs an archive or --prepare", () => {
  const { status, stderr } = run();
  assert.equal(status, 2);
  assert.match(stderr, /name a release archive/);
});

test("tells a blank window from a drawn one, whatever is around it", () => {
  // A 40x40 screen full of colors, with a white window in it that is then painted.
  const python = `
import sys, tempfile
sys.dont_write_bytecode = True
from importlib.machinery import SourceFileLoader
from importlib.util import module_from_spec, spec_from_loader
from pathlib import Path
loader = SourceFileLoader("vm_test_windows", sys.argv[1])
module = module_from_spec(spec_from_loader("vm_test_windows", loader))
loader.exec_module(module)
vm = module.WindowsVm.__new__(module.WindowsVm)
vm.tmp = tempfile.mkdtemp()
def screen(inside):
    pixels = bytearray()
    for y in range(40):
        for x in range(40):
            pixels += inside(x, y) if 10 <= x < 30 and 5 <= y < 25 else bytes((x * 6, y * 6, 7))
    vm.screenshot = lambda path, kind: Path(path).write_bytes(b"P6\\n40 40\\n255\\n" + pixels)
    return vm.colors_in({"x": 10, "y": 5, "width": 20, "height": 20})
print(screen(lambda x, y: b"\\xff\\xff\\xff"), screen(lambda x, y: bytes((x, y, 0))))
`;
  const { status, stdout, stderr } = spawnSync("python3", ["-c", python, script], { encoding: "utf8" });
  assert.equal(status, 0, stderr);
  assert.equal(stdout.trim(), "1 400");
});
