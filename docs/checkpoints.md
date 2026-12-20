# Milestone checkpoints

Live checks the owner runs on his real SillyTavern install and library at the end of a milestone, before it is called done. [checkpoints-runbook.md](checkpoints-runbook.md) has copy-paste steps for Windows. Day-to-day tasks do not wait for them: a task is finished when its acceptance criteria pass on scratch data ([development.md](development.md)). A checkpoint that fails becomes a `bug` issue with the numbers seen.

Rules for these runs: the SillyTavern folder is only read, card and chat text never goes into issues or commits, and the first run of anything that writes outside the data folder (the JSONL destination, an archive folder) points at an empty scratch folder.

## Imports

- [ ] `import-st <ST>/data/default-user` into a new data folder finishes, and its counts match the folder (about 2,380 cards, 560 chats). Read the skipped list; each entry has a reason.
- [ ] A second run reports everything unchanged and adds no versions.
- [ ] No file under the SillyTavern folder changed (compare modified times or a file listing from before and after).
- [ ] Groups, World Info, personas, presets, tags and Tag Merger rules arrived: spot-check five of each against SillyTavern.
- [ ] A snapshot from before the import is in `backups/`.
- [ ] World Info bindings arrived as attachments: pick three characters with a linked book (and extra books, if any are set) and two chats with a bound book, and compare `GET /api/chats/<id>/lorebooks` with what SillyTavern shows for them.
- [ ] Quick Reply sets arrived as quick replies. Plain text and built-in commands run; scripts that need STscript have no button by the message box (they are listed in the quick reply editor) and nothing ran by itself during or after the import.

## Card library

- [ ] The library list with the full library is usable within 1 second on the phone over LAN, and scrolls without blank gaps.
- [ ] A reload with nothing changed transfers no image bytes (browser network panel). No full-size image is fetched for a list.
- [ ] Animated cards show a still thumbnail in lists and animate only when opened.
- [ ] Search, tag filters, favorites and the random picker give sensible results on real names and tags.
- [ ] Export three cards (one large APNG) and open them in SillyTavern: text, lore and image are intact.
- [ ] Server idle memory with the library loaded is under 100 MB. The desktop window with 10 chat tabs is under 300 MB.

## Tags

- [ ] Imported Tag Merger rules are applied: tags merged there show merged here.
- [ ] Suggestions on the real tag set are mostly right; note the share accepted out of the first 50 reviewed.
- [ ] A merge or delete of a widely used tag takes a snapshot first and can be undone from it.

## Sources and updates

- [ ] Link the library to sources: sure matches link by themselves, uncertain ones wait for a yes.
- [ ] "Check now" on a few Chub cards shows a field diff, and accepting keeps the old version.
- [ ] Botbooru is contacted only on a click (import by link, check now), never by the watcher.

## Chats and generation

- [ ] Imported chats open at the last page with swipes and branches intact; a 5,000-message chat opens without loading it all.
- [ ] With KoboldCpp or Ollama: a reply streams, and it still completes and is saved when the phone drops off the network mid-reply.
- [ ] Three chats queued on one backend run in order; cancel stops the backend itself.
- [ ] An edit from a stale phone or tab gets the conflict choice and never overwrites newer text.

## JSONL destination

- [ ] Ticking the option writes nothing until the folder is confirmed with Start writing.
- [ ] Turned on with a scratch folder: every chat is written, and status counts match the files on disk.
- [ ] A new message or reply shows as not yet written, then reaches the file within seconds.
- [ ] SillyTavern opens a written chat and shows the same messages and swipes.
- [ ] Changing the folder, or turning it off and on, rewrites all chats in the new place.
- [ ] Only after the above: point it at the live SillyTavern chats folder, if wanted.

## Archive

- [ ] Archiving old image versions by age or size lowers disk use by the amount reported, and previews stay in the library.
- [ ] Restoring one archived image brings back the exact file (same hash).
- [ ] Nothing was deleted that was not asked for: version history is complete.

## HTTPS and remote access

- [ ] Tailscale Serve in front of `rustytavern --trust-proxy` ([https.md](https.md)): the phone opens the `ts.net` address, logs in, and the `rt_session` cookie is `Secure`.
- [ ] Through Serve, a reply streams token by token on the phone and a message sent on the desktop appears on the phone within a second.
- [ ] The same two checks through Caddy or nginx with a real certificate, if one is used.
- [ ] The PWA installs from the HTTPS address.
- [ ] A passwordless scratch data folder behind Serve without `--trust-proxy`: the phone gets the login screen with a note naming `--trust-proxy` and `user passwd`, never the app.

## Pairing a phone

- [ ] With the server listening on the LAN (`--host 0.0.0.0`, every account with a password): Settings, Paired devices, Pair a phone shows a QR code whose address is this computer's LAN address.
- [ ] Scanning it with the phone's camera opens RustyTavern signed in, with no password typed, and the desktop page says which device paired.
- [ ] Scanning the same code again is refused with a note to make a new one.
- [ ] Unpairing the phone from the desktop puts the phone on the login screen at its next action.
- [ ] With the server on localhost only, the page explains how to listen on the LAN and shows no QR code.

## Each release

- [ ] The desktop window opens with Servo, falls back to the system webview when Servo is missing, and the tray keeps the server running after the window closes.
- [ ] The phone PWA installs and reconnects after sleep without losing typed text.
