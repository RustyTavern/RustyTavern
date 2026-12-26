# Checkpoints runbook (Windows, PowerShell)

Copy-paste steps for the checks in [checkpoints.md](checkpoints.md) that need a person: the real SillyTavern library, a real phone, Tailscale and a real model. Everything else that used to be here is now an end-to-end test that CI runs on scratch data (see [Automated](#automated) at the end); do not repeat those by hand.

Rules for every step: the SillyTavern folder is only read, card and chat text never goes into an issue, and stop the server with Ctrl+C or `Stop-Process -Id`, never by name.

A failed check becomes a `bug` issue. Always include: the step number, the command, the exact message or number seen, and the server log lines around it.

## 0. Setup

Close SillyTavern first, and keep it closed until part A is done. It writes its own files while it runs (settings, backups, stats, vectors), and those writes would show up in the folder compare.

```powershell
cd C:\Users\rihoj\Documents\RustyTavern
git switch main; git pull
npm --prefix web ci
npm --prefix web run build
cargo build --release -p rt-server

$rt    = "C:\Users\rihoj\Documents\RustyTavern\target\release\rustytavern.exe"
$st    = "C:\Users\rihoj\SillyTavern\SillyTavern\data\default-user"
$data  = "$env:TEMP\rt-check\data"
$url   = "http://127.0.0.1:8800"
New-Item -ItemType Directory -Force $data | Out-Null

# Listing of the SillyTavern folder, to prove later that nothing in it
# changed. Leaves out what SillyTavern itself rewrites when it runs, in case
# it was open after all.
function StListing {
  Get-ChildItem $st -Recurse -File |
    Where-Object { $_.FullName -notmatch '\\(backups|vectors)\\' -and $_.Name -ne 'stats.json' } |
    Sort-Object FullName |
    ForEach-Object { "$($_.FullName)|$($_.Length)|$($_.LastWriteTimeUtc.Ticks)" }
}
StListing | Set-Content "$env:TEMP\rt-check\st-before.txt"
```

- [ ] The build finishes and `Test-Path $rt` prints `True`. If not: send the last 30 lines of the build output.

## A. Import the real library

```powershell
& $rt --data-dir $data import-st $st | Tee-Object "$env:TEMP\rt-check\import-1.txt"
& $rt --data-dir $data import-st $st | Tee-Object "$env:TEMP\rt-check\import-2.txt"
StListing | Set-Content "$env:TEMP\rt-check\st-after.txt"
Compare-Object (Get-Content "$env:TEMP\rt-check\st-before.txt") (Get-Content "$env:TEMP\rt-check\st-after.txt")
```

- [ ] Run 1's counts match the library (about 2,380 cards, 560 chats) and every `Skipped` line has a reason. Differs: send the count lines and the skipped file names (names only).
- [ ] Run 2 reports everything unchanged. Differs: send both runs' count lines.
- [ ] `Compare-Object` prints nothing. If it lists files under `chats`, `settings.json` or `QuickReplies`, check whether SillyTavern was open; if it was not, that is a bug: send the paths, not their contents.

```powershell
$server = Start-Process $rt -ArgumentList "--headless","--data-dir",$data -PassThru -NoNewWindow
Start-Process $url
```

- [ ] Your own Quick Reply sets: each set's buttons are there. Scripts that need STscript have no button by the message box and are listed in the quick reply editor. Differs: send the set name and button label.
- [ ] The checks in [checkpoints.md](checkpoints.md) under Imports, Card library, Tags and Chats that need the real library (spot checks, speed on the phone, memory). Note numbers, not text.

## B. Real model and search quality

- [ ] With your KoboldCpp or Ollama: a reply streams, and it still completes and is saved when the phone drops off the network mid-reply.
- [ ] Settings, Search, tick "Search by meaning". The first use downloads a model of about 130 MB. Describe something that happened in a chat using words that are not in it: the right message is in the first few results. Differs: say what rank it had and the top percent. No message text.
- [ ] While search is still preparing, a reply starts as fast as usual. Differs: send the delay in seconds.

## C. JSONL into SillyTavern

Only after the scratch folder checks pass in CI.

- [ ] In Settings, Files and SillyTavern, "Chat files for SillyTavern", tick the box, enter a scratch folder, press Start writing, wait for `N of N chats up to date`. Copy one written file into `<ST>\chats\<Character>\rt-check.jsonl`, open it in SillyTavern, compare messages and swipes, then delete it. Differs: say which message or swipe is wrong by position (for example "message 14, swipe 2 of 3 missing"), not its text.
- [ ] Only then, if wanted: point it at the live SillyTavern chats folder.

## D. Pairing a real phone

```powershell
Stop-Process -Id $server.Id
& $rt --data-dir $data user passwd default          # type a password twice
$server = Start-Process $rt -ArgumentList "--headless","--data-dir",$data,"--host","0.0.0.0" -PassThru -NoNewWindow
(Get-NetIPAddress -AddressFamily IPv4 | Where-Object { $_.PrefixOrigin -eq "Dhcp" }).IPAddress
```

Allow the Windows Firewall prompt for private networks. Open `$url`, log in as `default`, then Settings, "Account and devices", "Pair a phone".

- [ ] The address under the QR code is the LAN address printed above. Differs: send both.
- [ ] Scan with the phone's camera on the same Wi-Fi: RustyTavern opens signed in. Differs: send what the phone showed, the phone model and browser.

## E. Tailscale Serve and the phone

Needs Tailscale on this PC and the phone, with HTTPS certificates enabled for the tailnet.

```powershell
Stop-Process -Id $server.Id
$server = Start-Process $rt -ArgumentList "--headless","--data-dir",$data,"--trust-proxy" -PassThru -NoNewWindow
tailscale serve --bg 8800
tailscale serve status
```

- [ ] On the phone, open the `https://<machine>.<tailnet>.ts.net` address: login works, a reply streams token by token, and a message sent on the desktop appears on the phone within a second. Differs: say which failed.
- [ ] The phone browser offers Install or Add to Home Screen, and the installed app opens. Differs: send the browser and what the menu offered.

Fail-closed check through the real Serve (#337), on a passwordless scratch folder:

```powershell
Stop-Process -Id $server.Id
$server = Start-Process $rt -ArgumentList "--headless","--data-dir","$env:TEMP\rt-check\open" -PassThru -NoNewWindow
```

- [ ] With Serve still on, open the `ts.net` address on the phone: login screen with a note naming `--trust-proxy`, never the app. Differs: this is a security bug, send exactly what the phone could see.

```powershell
tailscale serve --https=443 off
```

## Clean up

```powershell
Stop-Process -Id $server.Id
tailscale serve status        # should list nothing
Remove-Item "$env:TEMP\rt-check" -Recurse -Force    # only after you have sent what you need
```

## Automated

These checks run in CI on every pull request (`e2e` job, `npm --prefix e2e test`), on synthetic data with a fake model server. Each line names the test file under `e2e/tests/`.

- Quick Reply import: counts on the first and second run, buttons in a chat, plain text sends as written, a script that needs STscript gets no button and runs nothing, nothing runs during import or page load, the SillyTavern folder is unchanged byte for byte. `import.spec.ts`
- Sending a message and getting a streamed reply (KoboldCpp and OpenAI-compatible), the message box stays usable, the chat list preview updates. `chat.spec.ts`
- Drop folder: a known card is matched and moved, not duplicated; a new card is imported. `drop.spec.ts`
- JSONL destination: ticking the box writes nothing until the folder is confirmed with Start writing, status counts equal files on disk, a new message reaches its file, a folder change and an off and on write every chat again. `jsonl.spec.ts`
- PNG folder mirror: the space is shown before anything is written, every character gets a file, edits, renames and the trash are followed, a change made just before a crash is written after the restart, and other people's files stay. `card-folder.spec.ts`
- Image archive: archive from the admin page, disk use drops by the reported size, history and thumbnails stay, put back restores the exact bytes with nothing damaged. `archive.spec.ts`
- Search by meaning (with a stand-in embedder): turning it on prepares every message, Meaning finds what Words does not, with a percent, and a result opens its chat at the message. `search.spec.ts`
- Safe mode: `--safe-mode`, turning it off from Settings, three crashed starts turn it on, one good start turns it off, data intact. `safemode.spec.ts`
- Pairing by the QR link in a second browser with a phone's screen: signed in once, the code refused the second time, unpair signs the phone out, localhost shows no QR code. `pairing.spec.ts`, `https.spec.ts`
- HTTPS with a self-signed certificate and behind a trusted proxy: `Secure` session cookie, streaming, a second tab sees a message within a second; `--trust-proxy` refuses to start without passwords; the passwordless account refuses proxied requests with the `--trust-proxy` note (#337). `https.spec.ts`
