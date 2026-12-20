# Checkpoints runbook (Windows, PowerShell)

Copy-paste steps for the pending checks in [checkpoints.md](checkpoints.md). Run the blocks in order in one PowerShell window unless a step says to open a second one. Each check has: what to do, what to expect, and what to send back if it differs.

Rules for every step: the SillyTavern folder is only read, card and chat text never goes into an issue, and stop the server with Ctrl+C or `Stop-Process -Id`, never by name.

A failed check becomes a `bug` issue. Always include: the step number, the command, the exact message or number seen, and the server log lines around it.

## 0. Setup

```powershell
cd C:\Users\rihoj\Documents\RustyTavern
git switch main; git pull
npm --prefix web ci
npm --prefix web run build
cargo build --release -p rt-server

$rt    = "C:\Users\rihoj\Documents\RustyTavern\target\release\rustytavern.exe"
$st    = "C:\Users\rihoj\SillyTavern\SillyTavern\data\default-user"
$data  = "$env:TEMP\rt-check\data"
$jsonl = "$env:TEMP\rt-check\jsonl"
$url   = "http://127.0.0.1:8800"
New-Item -ItemType Directory -Force $data, $jsonl | Out-Null

# Listing of the SillyTavern folder, to prove later that nothing in it changed.
Get-ChildItem $st -Recurse -File | Sort-Object FullName |
  ForEach-Object { "$($_.FullName)|$($_.Length)|$($_.LastWriteTimeUtc.Ticks)" } |
  Set-Content "$env:TEMP\rt-check\st-before.txt"
```

- [ ] The build finishes and `Test-Path $rt` prints `True`. If not: send the last 30 lines of the build output.

Parts A to F use a data folder with no password, on localhost. Parts G and H set a password.

## A. Quick Reply sets import

```powershell
(Get-ChildItem "$st\QuickReplies" -Filter *.json).Count     # sets in SillyTavern
& $rt --data-dir $data import-st $st | Tee-Object "$env:TEMP\rt-check\import-1.txt"
& $rt --data-dir $data import-st $st | Tee-Object "$env:TEMP\rt-check\import-2.txt"
```

- [ ] Run 1 prints a line `Quick replies: N new, 0 unchanged. M of the new ones are slash commands...`. N is the number of buttons across all sets, not the number of sets. Differs: send the `Quick replies` line, the set count, and any `Skipped` or `Note` lines that name a file under `QuickReplies` (file names only).
- [ ] Run 2 prints `Quick replies: 0 new, N unchanged.` with the same N. Differs: send both lines.

```powershell
$server = Start-Process $rt -ArgumentList "--headless","--data-dir",$data -PassThru -NoNewWindow
Start-Process $url
```

- [ ] Open any chat. The quick reply buttons show by the message box. Differs: say whether the bar is missing or which set is missing.
- [ ] Press a plain text button: its text is used as written. Press one that is a built-in command: it runs. Differs: send the button's label and the message shown.
- [ ] An entry that needs STscript has no button by the message box. It is listed in the quick reply editor (Edit on the row) with a "Not on the row" tag. Differs: send the label and where it showed.
- [ ] Nothing ran by itself: no chat got a new message during the import or when the page loaded. Differs: say which chat changed and when.

```powershell
Get-ChildItem $st -Recurse -File | Sort-Object FullName |
  ForEach-Object { "$($_.FullName)|$($_.Length)|$($_.LastWriteTimeUtc.Ticks)" } |
  Set-Content "$env:TEMP\rt-check\st-after.txt"
Compare-Object (Get-Content "$env:TEMP\rt-check\st-before.txt") (Get-Content "$env:TEMP\rt-check\st-after.txt")
```

- [ ] `Compare-Object` prints nothing (close SillyTavern first, it writes its own files). Differs: send the paths listed, not their contents.

Leave the server running for parts B to E.

## B. Drop folder

```powershell
$card = Get-ChildItem "$st\characters" -Filter *.png | Select-Object -First 1
Copy-Item $card.FullName "$data\default\drop\rt-drop-test.png"
Start-Sleep 12
Get-ChildItem "$data\default\drop" -Recurse | Select-Object FullName
```

- [ ] The file is gone from `drop\` and is in `drop\imported\`. Differs: send the listing and the log lines that mention `drop`.
- [ ] Library, Inbox lists the dropped card. Because the card was already imported, it is matched to the existing character and no second copy appears in the library. Differs: say whether it is missing from the inbox or the library now has two.
- [ ] Copy a card that is not in the library yet (any PNG card from elsewhere) the same way: it shows up as a new character within about 10 seconds. Differs: send the inbox entry's status text.

## C. JSONL destination (scratch folder only)

If an earlier run already turned it on, untick the box first. Then in the app: Settings, "Chat files for SillyTavern". Tick "Also save my chats as SillyTavern .jsonl files". Ticking only opens a "Write chat files" box; nothing is written yet.

```powershell
$jsonl
(Invoke-RestMethod "$url/api/jsonl/status") | Format-List
(Get-ChildItem $jsonl -Recurse -Filter *.jsonl).Count
```

- [ ] With the box open, status shows `enabled : False` and the file count is 0. Differs: send both.
- [ ] The box names the folder and the number of chats ("566 chats will be written to ..."). With the folder field empty it names the data folder's own chats folder. Differs: send what it says.

Paste the folder printed by `$jsonl` into the field and press Start writing.

```powershell
Start-Sleep 60
(Invoke-RestMethod "$url/api/jsonl/status") | Format-List
(Get-ChildItem $jsonl -Recurse -Filter *.jsonl).Count
```

- [ ] Status `folder` is the `$jsonl` folder (not `...\data\default\chats`), and the section says `Writing to <that folder>` and `N of N chats up to date` once it catches up (25 chats per 2 seconds, so about a minute for 560). Differs: send `folder`, the two numbers and how long you waited.
- [ ] The file count equals `written` in the status. Differs: send both numbers.
- [ ] Send a message in a chat and wait for the reply. While the reply is written the section shows one chat fewer up to date; about 5 seconds after the reply ends it is back to `N of N` and "last file written" shows the current time. Server administration, Background work: "Chat changes not yet in .jsonl files" is 0 again. That chat's file has one line more per message. Differs: send the counts you saw and the file's line count before and after.
- [ ] Change folder (button under the status) to `$env:TEMP\rt-check\jsonl2` and press Start writing: every chat is written again there. Untick and tick the box, then Start writing: same. Differs: send the status numbers.
- [ ] Optional, your call because it adds one file to SillyTavern: copy one written file into `<ST>\chats\<Character>\rt-check.jsonl`, open it in SillyTavern, compare messages and swipes, then delete it. Differs: say which message or swipe is wrong by position (for example "message 14, swipe 2 of 3 missing"), not its text.
- [ ] Do not point it at the live SillyTavern chats folder until all of the above pass.

## D. Image archive

In the app: Settings, Server administration, "Image archive". Set days to 0 and KB to 0.

```powershell
function Size($p) { (Get-ChildItem $p -Recurse -File | Measure-Object Length -Sum).Sum }
$before = Size $data; $before
```

A fresh import has no replaced images, so it may say "Nothing to archive with these limits". To make one: drop a card that has the same name and creator as a library card but a different image into the drop folder (part B), accept the update on that character, then reload the section.

- [ ] The section reports `X images (size) can be archived`. Press Archive, confirm. Differs: send the text shown.

```powershell
$after = Size $data; $before - $after
(Invoke-RestMethod "$url/api/archive") | ConvertTo-Json -Depth 4
```

- [ ] Disk use dropped by about the reported size minus the "stored in" size. Differs: send `$before`, `$after` and the JSON.
- [ ] The character's version history still lists every version, and the old image still opens from it. Thumbnails in the library look the same. Differs: send the character name position in the list (not the name) and what is missing.
- [ ] Press "Put back archived images", confirm: the count in the archive goes to 0 and the old image opens. In the browser's network panel the restore response shows `"damaged": 0`. Differs: send the response body.
- [ ] `Size $data` is back to about `$before`. Differs: send the three numbers.

## E. Search by meaning

In the app: Settings, Search, tick "Search by meaning", then press Open search.

```powershell
1..10 | ForEach-Object { (Invoke-RestMethod "$url/api/search/status") | ConvertTo-Json -Compress; Start-Sleep 30 }
```

- [ ] The first use downloads a model of about 130 MB, then `indexed` climbs toward `total`. Differs: send three status lines a minute apart and any log line with `embed` or `model` in it.
- [ ] While it is still preparing, send a chat message to your backend: the reply starts as fast as usual, and `indexed` stops rising while the reply streams. Differs: send the delay in seconds.
- [ ] In search, press Meaning and describe something that happened in a chat using words that are not in it. The right message is in the first few results, each with a percent badge. Differs: say what rank it had, or that it was missing, and the percent of the top result. No message text.
- [ ] Press Words with the same query: fewer or no results. That is expected and shows the two modes differ.
- [ ] A result opens its chat at that message. Differs: say where it landed.

## F. Safe mode

```powershell
Stop-Process -Id $server.Id
$server = Start-Process $rt -ArgumentList "--headless","--data-dir",$data,"--safe-mode" -PassThru -NoNewWindow
Start-Sleep 3
(Invoke-RestMethod "$url/api/health").safe_mode
(Invoke-RestMethod "$url/api/safe-mode") | Format-List
```

- [ ] `safe_mode` is `True` and `reason` is `requested`. Differs: send both outputs.
- [ ] The page shows a bar: "Safe mode: extensions and custom CSS are off." Custom CSS, if you set any, is not applied. Differs: send a screenshot.
- [ ] Settings, snapshots section: press "Turn off safe mode", reload the page: the bar is gone and custom CSS is back. Differs: send the toast text.

Now the automatic case: three starts in a row that never load a page. Close every RustyTavern browser tab first, or an open tab reconnects and counts as a good start.

```powershell
Stop-Process -Id $server.Id
1..3 | ForEach-Object {
  $p = Start-Process $rt -ArgumentList "--headless","--data-dir",$data -PassThru -NoNewWindow
  Start-Sleep 5; Stop-Process -Id $p.Id; Start-Sleep 1
}
Get-Content "$data\start-state.json"
$server = Start-Process $rt -ArgumentList "--headless","--data-dir",$data -PassThru -NoNewWindow
Start-Sleep 3
(Invoke-RestMethod "$url/api/safe-mode") | Format-List
```

- [ ] `active` is `True`, `reason` is `failed_starts`, `failed_starts` is 3. Differs: send `start-state.json` and the output.
- [ ] Open the page: the bar says "...because RustyTavern failed to start several times". Stop and start the server once more: safe mode is off by itself. Differs: send the `/api/safe-mode` output after the restart.
- [ ] Chats, characters and settings are all still there. Differs: say what is missing.

## G. Pairing a phone by QR scan

```powershell
Stop-Process -Id $server.Id
& $rt --data-dir $data user passwd default          # type a password twice
$server = Start-Process $rt -ArgumentList "--headless","--data-dir",$data,"--host","0.0.0.0" -PassThru -NoNewWindow
(Get-NetIPAddress -AddressFamily IPv4 | Where-Object { $_.PrefixOrigin -eq "Dhcp" }).IPAddress
```

Allow the Windows Firewall prompt for private networks. Open `$url` on the desktop, log in as `default`, then Settings, "Paired devices…".

- [ ] Press "Pair a phone": a QR code shows, and "Address the phone will open" is `http://<the LAN address printed above>:8800`. Differs: send the address shown (it is not secret on a LAN) and the one printed.
- [ ] Scan with the phone's camera on the same Wi-Fi and open the link: RustyTavern opens signed in, no password typed. The desktop page lists the phone under Devices. Differs: send what the phone showed and the phone model and browser.
- [ ] Scan the same code again (second phone or a private tab): refused, with a note to make a new code. Differs: send the text shown.
- [ ] Press Unpair next to the phone on the desktop, then tap anything on the phone: it shows the login screen. Differs: say what the phone could still do.

```powershell
Stop-Process -Id $server.Id
$server = Start-Process $rt -ArgumentList "--headless","--data-dir",$data -PassThru -NoNewWindow
```

- [ ] Back on localhost, the Paired devices page says "A phone cannot reach RustyTavern yet" with the three steps and no QR code. Differs: send a screenshot.

## H. HTTPS: Tailscale Serve and a reverse proxy

Needs Tailscale on this PC and the phone, with HTTPS certificates enabled for the tailnet.

```powershell
Stop-Process -Id $server.Id
$server = Start-Process $rt -ArgumentList "--headless","--data-dir",$data,"--trust-proxy" -PassThru -NoNewWindow
tailscale serve --bg 8800
tailscale serve status
```

- [ ] On the phone, open the `https://<machine>.<tailnet>.ts.net` address from the status: the login screen shows, and `default` with the password gets in. Differs: send the error page text.
- [ ] On the desktop, open the same `ts.net` address, log in, F12, Application, Cookies: `rt_session` has `Secure` ticked. Differs: send the cookie's flags (not its value).
- [ ] Start a reply on the phone: it streams token by token, not in one block. Differs: say whether it came in bursts or all at once.
- [ ] Send a message on the desktop: it appears on the phone within a second. Differs: send the delay.
- [ ] The phone browser offers Install or Add to Home Screen, and the installed app opens. Differs: send the browser and what the menu offered.

Fail-closed check for issue #337, on a second data folder with no password:

```powershell
Stop-Process -Id $server.Id
$open = "$env:TEMP\rt-check\open"
$server = Start-Process $rt -ArgumentList "--headless","--data-dir",$open -PassThru -NoNewWindow
Start-Sleep 3
(Invoke-RestMethod "$url/api/auth/me").handle
curl.exe -s -H "X-Forwarded-For: 203.0.113.7" "$url/api/auth/me"
```

- [ ] The first call prints `default`. The second prints a 401 body with `"error":"proxy_untrusted"` and a message naming `--trust-proxy` and `user passwd`. Differs: send both outputs.
- [ ] With Serve still on, open the `ts.net` address on the phone: login screen with that same note, never the app. Differs: this is a security bug, send exactly what the phone could see.

```powershell
tailscale serve --https=443 off
```

Caddy, only if you use it. This uses Caddy's own local certificate, so the browser on this PC trusts it after `caddy trust`; for a real name, use the Caddyfile in [https.md](https.md).

```powershell
Stop-Process -Id $server.Id
$server = Start-Process $rt -ArgumentList "--headless","--data-dir",$data,"--trust-proxy" -PassThru -NoNewWindow
$caddy = Start-Process caddy -ArgumentList "reverse-proxy","--from","localhost:8443","--to","127.0.0.1:8800" -PassThru -NoNewWindow
Start-Process "https://localhost:8443"
```

- [ ] Login works, `rt_session` is `Secure`, a reply streams token by token and a message sent in a second tab shows in the first within a second. Differs: send which of the four failed and the Caddy version (`caddy version`).

## Clean up

```powershell
Stop-Process -Id $server.Id
if ($caddy) { Stop-Process -Id $caddy.Id }
tailscale serve status        # should list nothing
Remove-Item "$env:TEMP\rt-check" -Recurse -Force    # only after you have sent what you need
```

## Not covered here

The other checkpoints (library speed on the phone, tags, sources, generation with a real backend, release checks) are in [checkpoints.md](checkpoints.md) without a script.
