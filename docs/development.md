# Developing on scratch data

Everything needed to build, test and run RustyTavern is in this repository. You do not need a SillyTavern install, the owner's plugins or his card library: features are written from `ARCHITECTURE.md`, `FEATURES.md` and the issue, not ported from other code, and every check below runs on data you generate. This page is for cloud agents and anyone on a fresh machine.

Checks that only make sense on a real library (2,000+ cards, years of chats) are the owner's job at the end of a milestone. They are listed in [checkpoints.md](checkpoints.md) and never block a task.

## Set up

`scripts/setup` does everything in this section on Linux and is safe to rerun (`--warm` also compiles the workspace so the first check is incremental). By hand:

You need Rust (rustup installs the version in `rust-toolchain.toml` by itself), Node.js 24 (`.nvmrc`) and, on Linux, the desktop window libraries:

```
sudo apt-get update && sudo apt-get install -y libgtk-3-dev libwebkit2gtk-4.1-dev
```

Without them `cargo build --workspace`, `cargo test --workspace` and clippy fail in `rt-webview-host`, the only crate that needs them. If you cannot install them, leave it out with `--exclude rt-webview-host`; `cargo build -p rt-server` works without them. CI still runs the full workspace.

Build the web client before the server, because the binary embeds `web/dist`:

```
npm --prefix web ci
npm --prefix web run build
```

## Update a checkout

`scripts/update [branch]` fetches, checks out `main` (or the branch you pass), fast-forwards it to origin, then runs `npm ci`, the web build and `cargo build -p rt-server --release`. It stops before changing anything if tracked files are dirty, the branch is missing on origin, or the branch has local commits. `--server-only` skips the desktop window and its GUI libraries. On Windows use `scripts\update.cmd` from cmd or `scripts\update.ps1` from PowerShell (`-ServerOnly` instead of `--server-only`); Git Bash can run the bash script. All three behave the same. The binary lands in `target/release/`.

## Raising Rust

`rust-toolchain.toml` names one exact version for development, CI, releases and the Servo window program. The `Dockerfile` names the same one, and `scripts/workflows.test.mjs` fails when they differ. Raise both together, in a pull request that does nothing else, and fix new lints there. The `rust:X.Y.Z-alpine` image can come out a few days after the Rust release; wait for it.

`toolchain-age.yml` runs every Monday and fails when the pin is more than two releases behind.

## Checks before a PR

`scripts/sync-main` merges main, renumbers a migration your branch adds, fixes i18n baseline conflicts and then runs `scripts/preflight`, which runs the checks below that apply to what your branch changed (`--full` for all of them). The pre-push hook that `scripts/setup` installs checks the branch name and runs `preflight --fast`, and its commit-msg hook checks the message (`scripts/conventions.mjs`, rules in `CLAUDE.md`).

The same commands CI runs. All of them pass on a clean checkout with no outside data.

```
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
npm --prefix web run check
npm --prefix web test
cargo run -p rt-perf --release -- check
npm --prefix e2e ci && npm --prefix e2e test
```

Line coverage of the Rust workspace is a report, not a check: the `Coverage` workflow (`coverage.yml`) runs on every push to `main` and by hand (`gh workflow run coverage.yml --ref <branch>`), and puts a per-crate table in the run summary with `lcov.info` as an artifact. It has no threshold and is not required. Locally: `cargo install cargo-llvm-cov`, then `cargo llvm-cov --workspace --summary-only`.

A first `cargo test --workspace` takes about 8 minutes of CPU on a cold cache. After a failure, rerun only the failing tests.

CI runs `cargo test` on Linux and Windows for every pull request that changes something Rust code reads and for every push to `main` or a `release/X.Y` branch. On a pull request it leaves out the slower crates that the change cannot reach (`scripts/rust-tests.mjs`); a push tests every crate. macOS runs once as a warning when a release branch is cut, and in the release build, because GitHub often has no macOS runner to give (#490). A macOS break in ordinary work shows up only then. Keep paths, line endings and process handling portable even when the PR's own checks are green.

Tests never call a real model or a real card site. Generation tests use the stand-in KoboldCpp in `crates/rt-gen/src/fake.rs` (`rt_gen::fake::FakeKobold`) or the llama.cpp router beside it (`fake_router.rs`), and source tests serve cards from a local listener (`crates/rt-server/src/tests/sources.rs`). Use the same helpers in new tests.

## Run the server on scratch data

The binary is named `rustytavern`. A machine with no display needs `--headless`, and a scratch `--data-dir` keeps runs apart. Without it a development build can open, and migrate, the library you really use ([where that is](desktop.md#where-your-data-is)):

```
cargo run -p rt-server -- --data-dir /tmp/rt-data --headless --port 8800
```

It listens on `127.0.0.1` with one local admin account, `default`, and no password. That account does not answer requests that carry a proxy's headers (`X-Forwarded-For` and the like, see [https.md](https.md)), so leave those out of test requests. Stop it with Ctrl+C or by its process id, never by name.

```
curl http://127.0.0.1:8800/api/health
curl http://127.0.0.1:8800/api/characters
```

Requests that change state need the `x-rt-csrf` header (any value) and, where the route takes one, an `op_id`. To look at the UI, open `http://127.0.0.1:8800/` in a browser; a headless browser such as Playwright's Chromium works for screenshots and click-through checks.

## Seed scratch data

Nothing here uses real cards or chats. Never commit card or chat text from a real library.

**A synthetic SillyTavern folder.** This script writes PNG cards (V2, `chara` chunk) and `.jsonl` chats in SillyTavern's layout, enough for the importer, the library, chats and swipes. It needs only Python 3.

```python
# seed.py: python3 seed.py <folder> [cards]
import base64, json, os, struct, sys, zlib

out = sys.argv[1]
cards = int(sys.argv[2]) if len(sys.argv) > 2 else 20

def chunk(kind, data):
    return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

def card_png(name, i):
    card = {"spec": "chara_card_v2", "spec_version": "2.0", "data": {
        "name": name,
        "description": f"Synthetic test character number {i}.",
        "first_mes": f"Hello, I am {name}.",
        "tags": ["synthetic", f"group-{i % 5}", "Sci-Fi" if i % 2 else "sci fi"],
        "creator": "seed",
    }}
    pixel = zlib.compress(b"\x00" + bytes([i * 37 % 256, i * 91 % 256, i * 53 % 256]))
    text = b"chara\x00" + base64.b64encode(json.dumps(card).encode())
    return (b"\x89PNG\r\n\x1a\n"
            + chunk(b"IHDR", struct.pack(">IIBBBBB", 1, 1, 8, 2, 0, 0, 0))
            + chunk(b"tEXt", text) + chunk(b"IDAT", pixel) + chunk(b"IEND", b""))

def line(name, is_user, minute, mes, **more):
    return json.dumps({"name": name, "is_user": is_user, "is_system": False,
                       "send_date": f"2026-01-01T00:{minute:02}:00.000Z", "mes": mes, "extra": {}, **more})

os.makedirs(f"{out}/characters", exist_ok=True)
for i in range(cards):
    name = f"Seed {i:03}"
    with open(f"{out}/characters/{name}.png", "wb") as f:
        f.write(card_png(name, i))
    if i < 5:
        os.makedirs(f"{out}/chats/{name}", exist_ok=True)
        rows = [json.dumps({"user_name": "You", "character_name": name, "chat_metadata": {}}),
                line(name, False, 0, f"Hello, I am {name}.")]
        for m in range(1, 1 + 10 * (i + 1)):
            rows.append(line("You", True, m % 60, f"Message {m}.") if m % 2
                        else line(name, False, m % 60, "two", swipes=["one", "two"], swipe_id=1, swipe_info=[{}, {}]))
        with open(f"{out}/chats/{name}/first.jsonl", "w") as f:
            f.write("\n".join(rows) + "\n")
print(f"wrote {cards} cards and {min(cards, 5)} chats to {out}")
```

```
python3 seed.py /tmp/st-seed 20
cargo run -p rt-server -- --data-dir /tmp/rt-data import-st /tmp/st-seed
```

The importer prints what it brought in (here: 20 characters, 5 chats, 155 messages). Raise the card count to try list behavior at size; the perf fixtures in `crates/rt-perf/src/bench.rs` cover the heavy cases (2,400 cards, long chats) with counts.

**Tags.** `import-st` takes tags from SillyTavern's settings file, not from the cards, so the cards above arrive untagged. To get card tags, the tag review inbox and suggestions (`Sci-Fi` and `sci fi` fold), import the same files through the drop folder or the API instead:

```
cp /tmp/st-seed/characters/*.png /tmp/rt-data/default/drop/      # picked up within 10 seconds while the server runs
curl -X POST -H 'x-rt-csrf: 1' --data-binary @card.png 'http://127.0.0.1:8800/api/characters/import?op_id=seed-0001'
```

**Other shapes.** The importer tests build small folders with groups, World Info, personas and presets: see `crates/rt-interop/tests/` for the file shapes to copy. Larger or odd images (APNG, big files) should be generated in the test that needs them, as `crates/rt-core/src/png.rs` tests do.

**A model to talk to.** There is no real backend in the cloud. Cover generation in Rust tests with `FakeKobold`. For a manually run server, start the fake model server and add it under Connections:

```
node e2e/fake-model.mjs --kind kobold --port 5001      # KoboldCpp at http://127.0.0.1:5001
node e2e/fake-model.mjs --kind openai --port 5002      # OpenAI-compatible at http://127.0.0.1:5002/v1
```

With `--kind llamacpp` it is a llama.cpp router with two models. It streams a fixed reply a word at a time (`--reply`, `--delay-ms`). With `--admin` the KoboldCpp one has models to switch between. Only reply quality on a real model is left to the owner.

**Search by meaning without the download.** `RUSTYTAVERN_TEST_EMBEDDER=hash` makes the server use a stand-in embedder (hashed character trigrams) instead of fetching the 130 MB model. It knows word stems, not meaning: use it to test the wiring, never to judge results.

## Test first

A change in behavior starts with its test. `CLAUDE.md`, "Test first", has the rules; this is how it looks.

The issue says what must be true:

> Given a message whose answer never reached the phone, and a server that was killed right after, when the phone sends the same message again, then the chat has it once.

The same words are the test, in a spec file under `e2e/tests/`:

```ts
import { And, Given, scenario, Then, When } from '../lib/scenario.ts';

scenario('a message sent again after a crash is stored once', async () => {
  const chat = await Given('a message whose answer never reached the phone', async () => { /* ... */ });
  await And('a server that was killed right after', async () => { /* ... */ });
  await When('the phone sends the same message again', () => { /* ... */ });
  await Then('the chat has it once', async () => { /* expect(...) */ });
});
```

`e2e/tests/retried-message.spec.ts` is the whole file. `scenario` is Playwright's `test`, so `page`, tags, `.skip` and the rest work as usual, and a step returns what its body returns. A scenario has one Given, one When and one Then, in that order, each followed by any number of And. One with a step missing or out of order fails and says so. A second When is a second behavior: write a second scenario.

Run it before the code exists. It has to fail because the behavior is missing: in `Then`, or in `When` if the new button or route is not there yet. The report says which step it was. A failure in `Given` is a mistake in the setup. Every scenario in the file has to be seen failing, so do not use `mode: 'serial'` in a new file: it skips everything after the first failure. Without it, Playwright goes on in a new worker, which runs `beforeAll` again on a fresh server. A scenario that counts on what an earlier one left behind then fails in its setup, so let each `Given` make what it needs. To check one alone: `npx playwright test tests/<file>.spec.ts -g "<title>" --trace off`. `PLAYWRIGHT_LIST_PRINT_STEPS=1` prints every step.

**The hard cases.** Most bugs that reviews find are in a case nobody wrote down. Before the red commit, go through these for each criterion:

- Two at once: a second reply, tab, device or background job while the first one runs.
- A change halfway: a setting, connection or message is edited or removed while a job uses it.
- A restart or a kill in the middle.
- The same request again, with the same `op_id`.
- A stale value: an old revision, or facts that were read before something changed elsewhere.
- A check or request that fails, is refused or takes too long.

Each one gets a scenario, or a word in the pull request on why it does not apply.

There is no Gherkin and no `.feature` file: the words would live in one file and the code that runs them in another, with a build step between, for the same report.

**Where a test goes.** Each criterion a user can see has at least one scenario in `e2e/`; it can go through the page or the HTTP API, crashes included (`server.stop('SIGKILL')`). Write a cargo test for a race, a conflict, a rule with many cases, such as a parser or a prompt's layout, and a rule a user cannot see. Cargo tests in `crates/rt-server/src/tests/` can call the routes too. Web logic without a page is a unit test in `web/`. Name those after the behavior (`a_retried_send_is_stored_once`) and write them first too.

## End-to-end tests

`e2e/` drives the real `rustytavern` binary on scratch data through a headless browser (Playwright) and plain HTTP. Each spec file seeds a synthetic SillyTavern folder (`e2e/lib/seed.ts`), imports it, starts its own server on a free port and stops it by process id; files run in parallel, tests inside one file run in order. CI runs them in the `e2e` job.

```
npm --prefix web run build && cargo build -p rt-server     # the suite uses target/debug/rustytavern (RT_BIN overrides)
npm --prefix e2e ci
npx --prefix e2e playwright install chromium               # once; skip where Chromium is preinstalled
npm --prefix e2e test                                      # or: npx --prefix e2e playwright test tests/chat.spec.ts
```

`tests/every-button.spec.ts` presses every button it can reach and fails on a page error, a console error, an answer of 500 or higher or a blank page. It takes about seven minutes on four cores and is not part of `npm test`: run it with `npm --prefix e2e run test:walk`. It finds new buttons by itself; one that must not be pressed goes in `LEFT_OUT` in that file, with why. Each press and the presses that led to it are in `walk.json` in its results folder.

A failed test keeps a trace and a screenshot in `e2e/test-results/` (`npx playwright show-trace <zip>`). Every feature a person can click or call starts with a scenario here: if a check would otherwise go into [checkpoints-runbook.md](checkpoints-runbook.md), write it as a test instead. Only checks that need the owner's real library, a real phone, Tailscale or a real model belong in the runbook.

## Release archives on other distributions

`scripts/vm-test` tests a Linux x86_64 release archive in virtual machines, to find what GitHub's Ubuntu runners hide, such as a library they already have. Run it by hand on a Linux computer with KVM. It needs no root. It does need QEMU, `ssh`, `genisoimage` and Podman, and names what is missing.

```
gh release download v0.5.0 -p '*x86_64-unknown-linux-gnu.tar.gz'
scripts/vm-test rustytavern-v0.5.0-x86_64-unknown-linux-gnu.tar.gz          # every machine
scripts/vm-test rustytavern-v0.5.0-x86_64-unknown-linux-gnu.tar.gz void     # one of them
scripts/vm-test --list
```

Each machine is tested in three stages, every one from a clean copy: `bare` (as installed), `desktop` (X11, without some libraries the window needs) and `webkit` (the desktop with those and WebKitGTK). The checks are `--version`, `--help`, `--headless` serving the page, and the window with each engine. On the `desktop` machine the program first has to name what is missing, then `--install-libraries` installs it, and then the Servo window has to open. The result is a table, and the exit code is 1 when a check failed.

The first run downloads the images and installs packages in them, which took about 10 minutes and 5 GB for two machines. Later runs take about 2 minutes. Everything is in `~/rt-vms` (`--dir` or `RT_VM_DIR` changes it): logs and screenshots in `results/`, images in `images/` and `prepared/`. Look at the screenshots too: a check only sees that something was drawn. Delete `prepared/` to get newer packages, or the whole folder to start over.

To add a distribution, add an entry to `MACHINES` in the script: an image address, the checksum file next to it, and the commands that install the desktop and WebKitGTK. `cloud` is for an image with cloud-init, `rootfs` for a root filesystem archive, which also needs commands that install a kernel. The archive is built for glibc, so Alpine and other musl systems cannot run it.

### Kept machines and upgrades

The tests above use a clean copy each time, because a missing library only shows on a clean machine. A kept machine is the other half: it stays between runs with RustyTavern and its data, so it shows what an upgrade does to a computer that already has both.

```
scripts/vm-test upgrade rustytavern-v0.4.0-x86_64-unknown-linux-gnu.tar.gz   # the first one installs
scripts/vm-test upgrade rustytavern-v0.5.0-x86_64-unknown-linux-gnu.tar.gz   # the next ones upgrade
scripts/vm-test status
```

`upgrade` takes the archive and, if you like, machine names. In each machine it:

1. takes a snapshot of the disk,
2. starts the installed version and reads all characters with their pictures, chats with their messages, and user settings,
3. unpacks the new archive over the old one, the way a person would, and starts it,
4. checks the version, that the page loads, and that everything from step 2 is still there and the same. New fields and new records are fine,
5. adds a character, a chat and a setting with the new version, for the next upgrade to find.

A good upgrade is the next starting point. After a failed one the machine is left as it is, so you can look at it, and it takes no new upgrade until you run `rollback` or `reset`. `before.json` and `after.json` in the results folder show what was compared.

| Command | What it does |
|---|---|
| `start MACHINE...` | Starts the machine with its desktop, opens RustyTavern and leaves it running. Prints the addresses for a VNC viewer and SSH, which only this computer can reach. |
| `screen MACHINE...` | Opens the screen of a running machine in GNOME Connections or another VNC viewer. |
| `stop MACHINE...` | Shuts it down. |
| `rollback MACHINE...` | Goes back to the disk from before the last upgrade, whether that failed or not. What you did in the machine since is gone. |
| `reset MACHINE...` | Deletes the kept machine and its data. The next `upgrade` or `start` makes a clean one. |

A kept machine is a full copy in `~/rt-vms/kept/`, 2 to 4 GB each, so deleting `prepared/` does not harm it. It has the desktop and WebKitGTK. Any local account can open its screen without a password while it runs. Use scratch data only.

### The Windows release in a virtual machine

`scripts/vm-test-windows` does the same for the Windows archive, in a Windows 11 machine with Secure Boot and TPM 2.0. It needs KVM, QEMU with its UEFI firmware (`edk2-ovmf`), `swtpm`, `ssh` and `genisoimage`, and no root.

```
gh release download v0.5.1 -p '*windows-msvc.zip'
scripts/vm-test-windows rustytavern-v0.5.1-x86_64-pc-windows-msvc.zip
scripts/vm-test-windows --prepare     # only build the machine
```

The first run downloads Microsoft's evaluation of Windows 11 Enterprise (7 GB) and installs it without questions. On the Fedora PC the installation took 10 minutes and 12 GB of disk, and a test after that under 2 minutes. Every test runs on a copy that is deleted afterwards, in two stages: `clean` is Windows as installed, `runtime` adds Microsoft's Visual C++ runtime, which many programs bring along. The checks are those of the Linux machines. A window check fails when the window is blank or the other engine opened it. Results are in `~/rt-vms/results/`, with a screenshot and a log for each window.

- **The evaluation lasts 90 days.** Windows then shuts down every hour, so the script builds a new machine after 85 days.
- **There is no graphics card in it.** Windows draws with its basic driver and Servo uses the processor through Direct3D. `window-servo` fails there with a release up to 0.5 (#1169). Drawing with a real graphics card is still a check by hand.
- The answers for Windows Setup and the scripts that run inside are in `scripts/vm-windows/`. A change to them builds a new machine.

## What cannot be checked here

Say so in the PR under "How to test" when a change touches one of these, and add it to [checkpoints.md](checkpoints.md) if it is not there:

- The desktop window and tray (needs a display; Servo needs its own build, see [desktop.md](desktop.md)).
- A real phone: PWA install, camera, flaky networks, on-screen keyboard.
- Real model backends (reply quality) and real card sites.
- Behavior and speed on the owner's real library.

## Working rules

The standing rules (branches and PRs, merging, bugs as issues, processes, style, git identity) are in `CLAUDE.md`. Contributors who are not agents follow the same rules.

## README pictures

`node scripts/readme-media.mjs` rewrites `docs/images/chat-desktop.png`, `chat-phone.png` and `handoff.gif` from synthetic cards, one scratch chat and the fake model server. It needs the web build, `cargo build -p rt-server`, `npm --prefix e2e ci` and Python 3 with Pillow. Run it after a visual change to the chat and commit the new files.
