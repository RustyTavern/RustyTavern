#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Prototype for #1108: presses buttons in the real window, in a vm-test machine.

  scripts/window-trial/trial.py ARCHIVE WEBVIEW SERVO [MACHINE...]

ARCHIVE is a release archive (it runs the server). WEBVIEW and SERVO are
rustytavern-webview and rustytavern-servo built with `--features automation`.
"""
import base64
import importlib.machinery
import importlib.util
import json
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request
from pathlib import Path

loader = importlib.machinery.SourceFileLoader("vm_test", str(Path(__file__).parents[1] / "vm-test"))
vmt = importlib.util.module_from_spec(importlib.util.spec_from_loader("vm_test", loader))
loader.exec_module(vmt)

ELEMENT = "element-6066-11e4-a52e-4f735466cecf"
DRIVER = {"debian-13": "export DEBIAN_FRONTEND=noninteractive; apt-get update -q && apt-get install -y -q webkit2gtk-driver",
          "void": "command -v WebKitWebDriver || find / -xdev -name WebKitWebDriver"}


class Page:
    def __init__(self, port, host):
        self.base, self.host = f"http://127.0.0.1:{port}", host
        made = self.call("POST", "/session", {"capabilities": {"alwaysMatch": {}}})
        self.at, self.browser = f"/session/{made['sessionId']}", made["capabilities"].get("browserName")

    def call(self, method, path, body=None):
        ask = urllib.request.Request(self.base + path, method=method, data=json.dumps(body).encode() if body is not None else None,
                                     headers={"Content-Type": "application/json", "Host": self.host})
        try:
            with urllib.request.urlopen(ask, timeout=30) as answer:
                return json.load(answer)["value"]
        except urllib.error.HTTPError as e:
            raise vmt.Failed(f"{method} {path}: {e.read().decode()[:400]}") from None

    def do(self, method, path, body=None):
        return self.call(method, self.at + path, body)

    def js(self, script, *args):
        return self.do("POST", "/execute/sync", {"script": script, "args": list(args)})

    def button(self, name):
        found = self.do("POST", "/element", {"using": "css selector", "value": f"button[aria-label='{name}']"})
        return found[ELEMENT]


def drive(port, host, png):
    page = Page(port, host)
    try:
        def ready():
            try:
                return page.button("Trash")
            except vmt.Failed:
                return None
        button = vmt.wait_for("the page", 30, ready)
        page.js("window.trusted=null;document.addEventListener('click',e=>window.trusted=e.isTrusted,{once:true,capture:true})")
        before = page.js("return document.body.innerText.includes('The trash is empty')")
        page.do("POST", f"/element/{button}/click", {})
        vmt.wait_for("the Trash page", 10, lambda: page.js("return document.body.innerText.includes('The trash is empty')"))
        trusted = page.js("return window.trusted")
        color = page.js("return getComputedStyle(arguments[0]).color", {ELEMENT: page.button("Characters")})
        png.write_bytes(base64.b64decode(page.do("GET", "/screenshot")))
        if before or trusted is not True:
            raise vmt.Failed(f"page open before the press: {before}, real click: {trusted}")
        return f"{page.browser}: pressed Trash and read its text; icon color should be {color}; screenshot {png.name}"
    finally:
        page.do("DELETE", "")


def in_machine(home, name, archive, webview, servo, out):
    disks = vmt.prepare(home, name)
    folder = out / name
    folder.mkdir(parents=True)
    disk = folder / "disk.qcow2"
    results = {}
    vmt.new_disk(disk, disks["webkit"])
    try:
        with vmt.Vm(home, disk, folder / "console.log", vmt.boot_args(vmt.MACHINES[name], disks["bare"])) as vm:
            for path in (archive, webview, servo):
                vm.copy_in(path, "tester")
            vm.ssh(f"mkdir app && tar xzf '{archive.name}' -C app --strip-components=1", "tester")
            driver = vm.ssh(DRIVER[name], timeout=600, check=False).stdout.strip().splitlines()
            vmt.start_desktop(vm)
            env = "DISPLAY=:0 XDG_RUNTIME_DIR=/run/user/$(id -u) LIBGL_ALWAYS_SOFTWARE=1"
            with vmt.app_running(vm, folder, "server", "--headless", 8801) as running:
                vmt.page_loads(*running)
                url = "http://127.0.0.1:8801/"
                engines = {
                    "webkit": (4455, f"(sleep 600 | {env} WEBKIT_INSPECTOR_SERVER=127.0.0.1:4466 ./{webview.name} --automation"
                                     f" --url {url} --profile-dir ~/p-webkit) & sleep 5;"
                                     f" exec $(command -v WebKitWebDriver || find /usr -name WebKitWebDriver 2>/dev/null | head -n 1)"
                                     " --port=4455 --target=127.0.0.1:4466"),
                    "servo": (4460, f"sleep 600 | {env} ./{servo.name} --automation 4460 --url {url} --profile-dir ~/p-servo"),
                }
                for engine, (port, command) in engines.items():
                    local = vmt.free_port()
                    with open(folder / f"{engine}.log", "w") as log:
                        ssh = subprocess.Popen(vm.ssh_args(command, "tester", ["-L", f"127.0.0.1:{local}:127.0.0.1:{port}"]),
                                               stdin=subprocess.DEVNULL, stdout=log, stderr=subprocess.STDOUT)
                    try:
                        time.sleep(12)
                        results[engine] = "yes, " + drive(local, f"127.0.0.1:{port}", folder / f"{engine}-page.png")
                    except (vmt.Failed, OSError) as e:
                        results[engine] = f"NO: {e} (WebKitWebDriver: {driver[-1:]})"
                    finally:
                        vm.screenshot(folder / f"{engine}-screen.png")
                        ssh.kill()
                        ssh.wait()
    finally:
        disk.unlink(missing_ok=True)
    return results


def main():
    if len(sys.argv) == 4 and sys.argv[1] == "--local":  # --local PORT PNG: a driver on this computer
        print(drive(int(sys.argv[2]), f"127.0.0.1:{sys.argv[2]}", Path(sys.argv[3])))
        return 0
    archive, webview, servo = (Path(p).resolve() for p in sys.argv[1:4])
    home = Path("~/rt-vms").expanduser()
    out = home / "results" / time.strftime("window-trial-%Y%m%d-%H%M%S")
    failed = False
    for name in sys.argv[4:] or ["debian-13", "void"]:
        for engine, result in in_machine(home, name, archive, webview, servo, out).items():
            failed |= not result.startswith("yes")
            print(f"{name} {engine}: {result}", flush=True)
    print(f"Logs and screenshots: {out}")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
