# Milestone checkpoints

Live checks the owner runs on his real SillyTavern install and library at the end of a milestone, before it is called done. [checkpoints-runbook.md](checkpoints-runbook.md) has copy-paste steps for Windows. Day-to-day tasks do not wait for them: a task is finished when its acceptance criteria pass on scratch data ([development.md](development.md)). A checkpoint that fails becomes a `bug` issue with the numbers seen.

Checks that need neither the real library nor a real device run as end-to-end tests in CI instead (`e2e/`, listed at the end of the runbook), and are not repeated here. New features ship with such a test, so this list only grows with checks that truly need a person.

Rules for these runs: the SillyTavern folder is only read, card and chat text never goes into issues or commits, and the first run of anything that writes outside the data folder (the JSONL destination, an archive folder) points at an empty scratch folder.

## Imports

- [ ] `import-st <ST>/data/default-user` into a new data folder finishes, and its counts match the folder (about 2,380 cards, 560 chats). Read the skipped list; each entry has a reason.
- [ ] A second run reports everything unchanged and adds no versions.
- [ ] No file under the SillyTavern folder changed (compare modified times or a file listing from before and after).
- [ ] Groups, World Info, personas, presets, tags and Tag Merger rules arrived: spot-check five of each against SillyTavern.
- [ ] A snapshot from before the import is in `backups/`.
- [ ] World Info bindings arrived as attachments: pick three characters with a linked book (and extra books, if any are set) and two chats with a bound book, and compare `GET /api/chats/<id>/lorebooks` with what SillyTavern shows for them.
- [ ] MemoryBooks books arrived as memory books: for three chats with one, compare the Memories panel with the book in SillyTavern (count, titles, and the messages each memory covers), and read the notes in the import report. Run the import again: it adds no memories.
- [ ] Your own Quick Reply sets arrived with every button. Scripts that need STscript have no button by the message box and are listed in the quick reply editor.

## Card library

- [ ] The library list with the full library is usable within 1 second on the phone over LAN, and scrolls without blank gaps.
- [ ] A reload with nothing changed transfers no image bytes (browser network panel). No full-size image is fetched for a list.
- [ ] Animated cards show a still thumbnail in lists and animate only when opened.
- [ ] Search, tag filters, favorites and the random picker give sensible results on real names and tags.
- [ ] Export three cards (one large APNG) and open them in SillyTavern: text, lore and image are intact.
- [ ] Server idle memory with the library loaded is under 100 MB. The desktop window with 10 chat tabs is under 300 MB.

## Tags

- [ ] Imported Tag Merger rules are applied: tags merged there show merged here.
- [ ] Suggestions on the real tag set are mostly right; review the first 50 suggestions, accepting the right ones and rejecting the wrong ones, and note how many of the 50 you accepted (for example 41 of 50). Most accepted means the suggestions are good.
- [ ] A merge or delete of a widely used tag takes a snapshot first and can be undone from it.

## Sources and updates

- [ ] Link the library to sources: sure matches link by themselves, uncertain ones wait for a yes.
- [ ] "Check now" on a few Chub cards shows a field diff, and accepting keeps the old version.
- [ ] Botbooru is contacted only on a click (import by link, check now), never by the watcher.

## Chats and generation

- [ ] Imported chats open at the last page with swipes and branches intact; a 5,000-message chat opens without loading it all.
- [ ] With KoboldCpp or Ollama: a reply streams, and it still completes and is saved when the phone drops off the network mid-reply.
- [ ] Three chats queued on one backend run in order; cancel stops the backend itself.
- [ ] On the phone, in airplane mode: send two messages, close the browser, open it again and turn the network back on. Both arrive once, in order, with one reply. Repeat on a weak connection (lift, train).
- [ ] An edit from a stale phone or tab gets the conflict choice and never overwrites newer text.
- [ ] Image attachments (#114): KoboldCpp with Gemma 3 4B and its mmproj, Check again on the connection (it then says "sees images"), attach a photo, and the reply describes it. The same with no mmproj says the model cannot see images.
- [ ] Switching models (#1197): start KoboldCpp with `--admin --admindir <folder>` and one model, with another `.gguf` and a `.kcpps` in that folder. Under Connections, add it twice and pick a different file for each. Replies in two chats, one per connection: the chat says "Loading model" and the file, then the right model answers, and Check again shows its context size. Stop during a load ends the reply, and the next one waits for the load. A `.gguf` too big for your memory gives an error that names it, and no other model answers. Pick the config you started KoboldCpp with: the error says to pick "The model KoboldCpp started with", which then works. A config that takes longer than 10 minutes to load (#1212): the reply ends with an error, and a message sent once KoboldCpp is back is answered without another load. Close KoboldCpp more than a minute into the load of a config it has not loaded before, and start it by hand with another model (#1254): the reply ends with an error that names that model, and the next message loads the config.
- [ ] Switching models on llama.cpp (#1198): start `llama-server --models-dir <folder>` with no model, two or more models in the folder, one of them with its mmproj in a subfolder. Under Connections, add it and then a second profile with another model. Adding, Check again and picking load nothing (llama.cpp's window shows it). Replies in two chats, one per profile: the chat says "Loading model" and the name, then the right model answers, and the connection shows the context size of one slot. A photo reaches the model with the mmproj. Then start it with `--models-max 1` and press Check again: the page warns that replies can wait. Send a reply while a summary is being written with the other model: the summary steps aside, the reply comes, and the summary starts again after it. Send two replies with different models at once: both come, and llama.cpp's window shows one load for each.
- [ ] The same with two replies at once: both models write at the same time when both fit. With `--models-max 1` the second reply waits for the first, and a summary that is being written makes room for a reply.
- [ ] On that server, Stop during a load ends the reply. A model too big for your memory gives an error that names it. With `--no-models-autoload`, a model that is not loaded gives an error that says so, and a loaded one answers.
- [ ] llama.cpp with one model and two slots (#1222): start `llama-server -m <model>.gguf -c 16384 -np 2` and add it under Connections. It shows 8,192 tokens of context.
- [ ] The first reply with a `.kcpps` restarts KoboldCpp twice (the start model, then the config), later ones once.
- [ ] The same with `--adminpassword`: the page asks for the password, a wrong one is refused, and the right one shows the files and loads them.
- [ ] A swapped model (#1235): add KoboldCpp by its OpenAI-style address (`http://127.0.0.1:5001/v1`) with vLLM picked as the service. It is called "OpenAI-compatible", not vLLM. Restart KoboldCpp with another model and press Check again: the profile says that its model is not listed any more, and its Edit page offers the new one.
- [ ] For each hosted service you have a key for (Mistral, DeepSeek, xAI, Groq, NovelAI): pick it under Connections, Check, Add, and send a message. The reply streams, Stop stops it, and nothing in the error or the prompt inspector says a setting was refused.
- [ ] OpenAI with a model that thinks (o4-mini or any GPT-5) and with a GPT-4 model, and xAI with a Grok model that thinks: send a few messages in one chat. No error about `stop`, and no reply goes on with a line that starts with your name.
- [ ] A wrong key on the same service gives an error that says to fix the key, both on Check and on a reply.
- [ ] A model that thinks (DeepSeek, Mistral with thinking, Groq qwen) shows its thinking in a block above the reply that folds when the reply starts, none of it in the reply itself, and with a very short reply length says to raise it.
- [ ] A model that thinks on KoboldCpp, Ollama or llama.cpp (Qwen3, DeepSeek R1 distill): its thinking is in the block above the reply too, also with a prompt format that ends with `<think>`, and a summary it writes has no thinking in it.
- [ ] vLLM and TabbyAPI, if you run them: Check names the server and its context size, and replies stream as text and as chat.
- [ ] AI Horde with an empty key: the chat says how many requests are ahead, a reply arrives after the wait, and stopping one while it waits makes it disappear from the Horde (your user page there shows no request left).
- [ ] On the phone, the attach button offers the camera and a photo taken there arrives in the chat.
- [ ] In the desktop window, dropping an image file on the chat attaches it.
- [ ] On Windows and on macOS with a 1366x768 screen (or the display set to it), `rustytavern --webview=system` on scratch data opens with the whole window on the screen, off the taskbar or the Dock (#1174). On a large screen it still opens at 1280x860. The size rule is unit tested; the Windows and macOS build of the call to tao's `available_monitors` was not compiled in the cloud.
- [ ] Guide the next reply and Write my reply for me: a real model follows the instruction and does not mention it.
- [ ] Revise with an instruction on an edited reply: a real model returns the whole reply with the change made, keeps the manual edits, and does not mention the instruction.
- [ ] Fix grammar on a few older replies with your usual model and settings: mistakes are gone, the wording, markup and paragraphs are the same, and few repairs wait for review. For one that does, "review fix" shows a diff you can judge. Then run `/fix-grammar` over a longer range and check that the Grammar fix limit you like (Settings, Reply settings, Limits) leaves few to review.

## Trackers (0.5)

- [ ] With your usual model, turn on Stats and Scene in a chat you know and write ten messages. The states match the story, failed updates are rare, and a reply never waits for an update.
- [ ] The next replies take the states into account without quoting them.
- [ ] On the phone, the tracker sheet opens from the chat menu, and the keyboard does not cover the value you type.

## JSONL destination

- [ ] SillyTavern opens a written chat and shows the same messages and swipes.
- [ ] Only after that: point it at the live SillyTavern chats folder, if wanted.

## PNG folder mirror

- [ ] On the real library, pointed at an empty scratch folder: the space shown first is close to what the folder ends up using, and a large animated card still animates when opened from there.
- [ ] SillyTavern imports a few of the written cards.

## Archive

- [ ] On the real library, archiving old image versions lowers disk use by the amount reported, and the library still looks the same.

## HTTPS and remote access

- [ ] Tailscale Serve in front of `rustytavern --trust-proxy` ([https.md](https.md)): the phone opens the `ts.net` address, logs in, and the `rt_session` cookie is `Secure`.
- [ ] Through Serve, a reply streams token by token on the phone and a message sent on the desktop appears on the phone within a second.
- [ ] The same two checks through Caddy or nginx with a real certificate, if one is used.
- [ ] The PWA installs from the HTTPS address.
- [ ] `rustytavern --host 0.0.0.0 --tls-cert ... --tls-key ...` without `--headless`: the window opens and logs in, and after quitting from the tray and starting again it is still logged in with the same tabs open. The phone opens the `https://` address, and `http://<computer>:8801` does not answer from the phone.
- [ ] A passwordless scratch data folder behind Serve without `--trust-proxy`: the phone gets the login screen with a note naming `--trust-proxy` and `user passwd`, never the app.

## Themes

- [ ] Settings, Appearance: importing two or three of your own SillyTavern themes gives readable pages in roughly the same colors, and the list of ignored settings holds nothing you miss.

## Pairing a phone

- [ ] With the server listening on the LAN (`--host 0.0.0.0`, every account with a password): Settings, Account and devices, Pair a phone shows a QR code whose address is this computer's LAN address.
- [ ] Scanning it with the phone's camera opens RustyTavern signed in, with no password typed, and the desktop page says which device paired.

## Copying to a phone

- [ ] With RustyTavern running on the phone (Android app) and the desktop server listening on the LAN: Settings, Copy to another server, make a copy link for a few real characters on the desktop, enter it on the phone, and allow the address. The chats, images and the persona look the same on both.
- [ ] Write on in one of those chats on the desktop and copy again: the phone's chat gains the new messages.

## Server on Android

Install the app as in [android.md](android.md), "Install a test build", and add a KoboldCpp or Ollama connection.

- [ ] The app installs and opens, and **Open RustyTavern** shows the web client in Chrome.
- [ ] After **Allow running with the screen off**, the button is gone.
- [ ] Send a message, lock the screen at once, wait until the model has finished, unlock: the whole reply is there. Do it unplugged.
- [ ] The same with the phone left locked and still for an hour before unlocking: the server still answers.
- [ ] A Chub card imports by link (HTTPS works on the phone).

## Windows console

- [ ] Double-clicking `rustytavern.exe` in Explorer opens the desktop window and no console window, and `logs\rustytavern.log` in the data folder (`%LOCALAPPDATA%\RustyTavern` for a new library) gains lines.
- [ ] In PowerShell, `rustytavern.exe --help`, `--headless` and `user add name` print and prompt in that terminal.

## Card review (0.3)

- [ ] With your usual model, review three cards you know well (Characters, Edit, Review this card). The findings read as suggestions, not as "cannot be read", and at least one Accept button works.

## Extension sandbox (0.3)

The spike in `spikes/extension-sandbox/` ran Chromium, WebKitGTK and Servo on Linux. These engines need a real machine. Each run takes about 3 minutes and needs Node; it starts its own test servers on free ports and stops only the window it opened. Pass when `results/<label>.json` has no `LEAK` row in the `worker` or `worker-data` modes (compare with `RESULTS.md`).

- [x] WebView2 (Windows), passed 2026-12-22, same verdicts as Chromium: `cargo build --release --manifest-path spikes/desktop-engine/host-wry/Cargo.toml`, then `$env:LABEL="webview2"; node spikes/extension-sandbox/run.mjs cmd spikes/desktop-engine/host-wry/target/release/host-wry.exe`.
- [ ] Servo on Windows: the same with `LABEL=servo-windows` and `spikes/desktop-engine/host-servo` (Servo 0.9.0, takes the URL as its argument).
- [ ] The extension host itself, in the Windows app window (WebView2), the Servo window, and Safari or an iPhone: install `sdk/ui/examples/word-count` from Settings, Extensions, turn it on, open its panel from the chat menu, press "Count only my messages" and reload. Pass when the panel shows numbers and the setting stays.
- [ ] Message renderers in the same places (0.4): install `sdk/ui/examples/message-marks`, open a long chat and flick through it with a finger. Pass when every message on screen gets its word count and the chat neither jumps nor stops mid-flick.
- [ ] Safari or WKWebView (macOS or iPhone): `node spikes/extension-sandbox/run.mjs url`, open the printed address in Safari on the same machine; the run ends by itself.

## Server extensions (0.4)

- [ ] On Windows, macOS and the Android app: install the folder `sdk/server/examples/story-clock` from Settings, Extensions, turn it on, and send a message. Pass when the prompt inspector shows "It is 08:00 in the story." and the panel "Story clock" in the chat menu shows 08:10 after the reply.

## Card creator (0.4)

The tests use a fake model.

- [ ] With your usual model: install Card creator from Settings, Extensions, turn it on, open it from the character library and make a card from one sentence. Pass when the questions, the card, a test chat reply and the check are readable and no step says that the answer could not be read. Try a small local model too.
- [ ] In the Windows app window (WebView2), the Servo window and on a phone: **Download PNG card** saves a file, and importing it gives the same character.

## Tool calling (0.3)

Settings, Tools and skills: set Roll dice to **Ask first**. In a chat, write "Roll 2d6 for me with your tool."

- [ ] KoboldCpp and Ollama with a model of 8B or more: the reply asks, **Allow** runs it, and the reply goes on with the number rolled.
- [ ] One hosted chat service (OpenAI, OpenRouter, Anthropic or Gemini): the same.
- [ ] DeepSeek with thinking: a second message after a reply that used a tool gets an answer, not an error about `reasoning_content`.
- [ ] Gemini 3: the reply goes on after the tool call, without an error about a thought signature.
- [ ] Settings, Presets: give your active preset a "State as a tool result" and a "Call every reply starts with" entry. A reply on Gemini 3 and on Claude uses both, without an error.
- [ ] Pick one of your own SillyTavern chat completion presets for a chat (connection button, Preset). The prompt inspector lists its entries in their order, and replies on a hosted model follow them. No error about temperature or another value from the preset.
- [ ] Leave a question open, restart RustyTavern, then press **Allow**: the reply goes on.

## MCP servers and skills (0.3)

- [ ] Settings, Tools and skills, Add MCP server, a program: `npx` with `-y` and `@modelcontextprotocol/server-everything`. It is added with its tools. Set one to **Ask first** and have a model call it.
- [ ] The same on Windows from the desktop app: no console window opens, and Task Manager shows no `node` left after the server is turned off for a minute, or after RustyTavern is closed.
- [ ] A hosted MCP server with an API key: it is added, and a model calls one of its tools.
- [ ] Add the folder of a real skill, then ask a model of 8B or more for something it covers: the reply shows **Load skill** and follows the instructions.

## SillyTavern extensions (0.4)

Settings, Extensions: allow SillyTavern extensions, install all three and turn them on.

- [ ] Their panels open from the chat menu and look right in the Servo window, the system webview on Windows, and on the phone. Text can be typed and lists picked in them.
- [ ] Dice: set its tool to **On** in Settings, Tools and skills and ask a real model to roll. It calls the tool and uses the result.
- [ ] Objective: generate tasks with your usual model, then play a few messages with a check every message. A finished task gets checked off.
- [ ] WTracker: make a tracker with your usual model in a chat you know. It fits the schema, and the next reply takes it into account.
- [ ] A chat from SillyTavern that already had Objective tasks or trackers shows them.
- [ ] With all three on, replies start as fast as before.

## Questions from the model (0.3)

Settings, Tools and skills: set Ask you questions to **On**. In a chat, write "Ask me with your tool which door I take, with two choices."

- [ ] The question shows with its choices and a box for another answer, on a small local model and on one hosted service.
- [ ] Lock the phone while it waits, then answer from the desktop. The reply goes on and uses the answer.
- [ ] Over a few normal messages the model does not ask more than you like.

## Images and videos in messages (0.4)

- [ ] Open a card whose greeting has images and one with a video. Allow the site: both show, in the browser, the Servo window and on the phone.
- [ ] On the phone, the video plays and can be moved to a later point.

## Servo through Direct3D on Windows

On a Windows computer with an NVIDIA or AMD card, and on one whose only graphics card is Intel's. The virtual machine has none.

- [ ] The window opens with Servo (`engine=servo` in the log) and text, pictures and colors look as before. Scrolling a long chat, resizing the window and moving it to another screen leave no blank or smeared parts.
- [ ] While scrolling a long chat, Task Manager shows `rustytavern-servo.exe` using the graphics card, not only the processor. With Intel graphics and a second card, it is the second card.
- [ ] With the window open for more than 30 seconds, Win+Ctrl+Shift+B restarts the graphics driver. The window draws again, or its end is reported (save your work first: other programs can stop).

## File drop in the Servo window

- [ ] In the Servo window, dragging two PNGs from Explorer onto an open chat attaches both. With two chats side by side, they land in the one under the pointer.
- [ ] Dragging a `.txt` file onto the chat says it is not a PNG, JPEG, GIF or WebP image.

## Desktop window engine

- [ ] In the Servo window, Settings, Tabs and notifications, Desktop window: pick the system engine, quit from the tray and start again. The window opens with the system webview, the setting shows it as picked, and the restart note is gone. Pick the built-in engine and restart to go back.

## Settings index (0.5)

- [ ] In the desktop window, with each engine: open Settings, find "window engine" and press Enter. Tabs and notifications opens with Desktop window marked, and Server has **Change server…**.

## One program to open (0.5)

On Windows and macOS, with an unpacked release archive:

- [ ] The top folder shows one program, `rustytavern`. Opening it shows the built-in engine's window.
- [ ] Opening `lib/rustytavern-servo` starts RustyTavern with the same library, and no `data` folder appears in `lib`.
- [ ] Unpack over a 0.4 folder and open `rustytavern`: Task Manager shows the window program running from `lib`.

## Window on another server (0.4)

On Windows, with a server on another machine:

- [ ] **Change server...** in the tray menu asks for an address. Connecting to the other machine shows its login, and links in Settings lead back to the same page. Try both engines.
- [ ] Quit and start again: the window opens on the other server, and `http://127.0.0.1:8800` answers nothing on this computer.
- [ ] Turn the other server off and start again: the page says nothing answered, and **Use this computer** opens your own library.

## Prompt order (0.5)

With a real model, in Settings, Prompt, Prompt order:

- [ ] Move Summary and Memories above the card in a long chat: replies still know both, and the character stays itself.
- [ ] Move Post-history instructions or the system prompt after the chat history, on a KoboldCpp connection and on a hosted chat service: both answer normally. Some hosted services refuse or move a system message that comes late.
- [ ] Switch Example dialogue off: replies stay in character and get shorter prompts.

## Recall earlier messages (0.6)

In a real long chat, with a real model, switch on **Recall earlier messages** in Settings, Long chats:

- [ ] Mention something from near the start, in other words around the same key word. **See and edit the prompt** lists the message it came from, and the reply knows it.
- [ ] Play ten ordinary turns on **Balanced** and look at what was recalled each time: about a third of the turns, mostly something that fits. Note what does not belong, and whether **Quiet** or **Catch nearly every mention** suits the chat better.
- [ ] Replies treat the excerpts as past and do not repeat them.
- [ ] On KoboldCpp, the time before the first word stays about the same as with it off. Use a chat longer than the context: the size of the excerpts changes from turn to turn, and with it the oldest message that fits.

## DRY range (#990)

With a real model on KoboldCpp, in Settings, Reply settings, More samplers:

- [ ] Set DRY multiplier to 0.8 and DRY range to 0 in a chat where a phrase comes back from several messages ago: the next replies stop using it. With DRY range empty, the phrase can still come back.

## Each release

- [ ] The desktop window opens with Servo, falls back to the system webview when Servo is missing, and the tray keeps the server running after the window closes.
- [ ] On a Linux desktop with Wayland, with each engine: closing the window makes it go away within 3 seconds. With tray icons (KDE Plasma) the tray opens it again; without them (plain GNOME) RustyTavern quits.
- [ ] On Linux without tray icons (plain GNOME): wait 30 seconds, then end `rustytavern-servo` in the system monitor. A message says that the window stopped and names an address, and that address works in a browser before and after the message is closed.
- [ ] On a Mac laptop (macOS): the Servo window opens with its bottom row above the Dock.
- [ ] The phone PWA installs and reconnects after sleep without losing typed text.

## Scrolling up in a long chat (#1192)

- [ ] On Windows, in the Servo window: in a chat of 400 or more messages with pictures, scroll up 40 notches, wait 2 seconds, then scroll 30 up and 30 down. The same message is at the top. Three tries from different places.

## Extension catalog (0.4)

Needs `catalog/extensions.json` on `main`. The tests use a site on the same machine, not GitHub.

- [ ] Settings, Extensions, **Browse the catalog…** lists Word count. **Look…**, **Install** and **Turn on** work, and **Check for updates** finds none.
- [ ] Paste `https://github.com/RustyTavern/RustyTavern/tree/main/sdk/ui/examples/word-count` as the address of an extension: it shows the same extension.
- [ ] The catalog lists Story clock (0.5). It installs, and after turning it on the prompt inspector shows "It is 08:00 in the story."

## Message box text layers (#949)

- [ ] On Windows, in the Servo window and the system webview: edit a message long enough to scroll that has actions, speech and em dashes. The caret stays on its letter at the start, middle and end.

## File picker of the Servo window on Linux

- [ ] On a normal Linux desktop, a USB stick that is plugged in shows on the left of the file picker, and a card on it can be imported. At a display scale other than 100% the picker is sharp and a click lands on the right row.

## Missing libraries of the window on Linux

- [ ] On a KDE Plasma or GNOME computer without `libxkbcommon-x11` (X11 session), start `rustytavern` from the file manager. A message names it, **Install...** shows the command, the system asks for the password, and then the window opens. Closing the password prompt installs nothing and says so.
