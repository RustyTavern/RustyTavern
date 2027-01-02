# RustyTavern Architecture (draft v0.2)

Status: draft. v0.2 records the owner's answers to the v0.1 open questions (section 18). Items still marked **Proposed** need a yes before code starts. The feature list and priorities live in `FEATURES.md`; work is tracked in the GitHub Project.

## 1. What RustyTavern is

A new chat frontend for LLM roleplay, written from scratch in Rust and designed around its own goals: no lost replies, safe use across phone and PC, fast with large libraries, low memory, and memory, tags, groups and character management built in. SillyTavern (ST) is the inspiration and what people will be coming from, so RustyTavern interoperates with it: it reads and writes the formats people already have (PNG cards, `.jsonl` chats, World Info, presets) and offers the features they rely on. It does not copy ST's code or structure. Features are also drawn from other frontends and from the most popular ST extensions (see `FEATURES.md`).

The design choice that most sets it apart: **the server owns all state, including generations in flight.** In ST the browser holds the chat, calls the model through the server, and uploads the whole chat file when it decides to save. Every problem below comes from that:

| Problem today | Where it comes from in ST | RustyTavern answer |
|---|---|---|
| A reply is lost when the phone drops signal or sleeps | The reply only exists in the browser until it calls `/api/chats/save` | Server runs the generation and writes tokens to the DB as they arrive (section 5) |
| A stale tab overwrites newer history | `/save` replaces the whole `.jsonl`; the integrity check is a per-chat UUID, not a version, so any tab with the same chat passes (`src/endpoints/chats.js` `checkChatIntegrity`) | Clients never upload a chat. They send small operations with a base revision (section 6) |
| Slow list with 2,382 cards | Full avatars for APNGs, `no-store` in Firefox (PRs #6276, #6277) | Content-hashed immutable thumbnail URLs, static APNG thumbnails, compact list index (section 12) |
| 4.3 MB settings re-uploaded on every save | One `settings.json` blob that every extension writes into (MemoryBooks PR #85) | Settings and extension state are rows, saved by key (section 4) |
| Browser tabs eat memory, but tabs are how you queue chats on a slow GPU | Each chat needs its own browser tab and ST page | Desktop window with in-app tabs that never unload, plus a server-side generation queue (sections 5, 14) |
| Stream Keeper, Botbooru Bridge, Tag Merger need server plugins plus UI extensions plus userscripts | ST has no server-side job model | Built in as core modules |

## 2. Lessons from the reference and other projects

**SillyTavern (AGPL-3.0).** Huge feature surface and the formats everyone uses. The frontend is jQuery over global state, and extensions import internals straight from `script.js` (`tags`, `tag_map`, `characters`, `deleteCharacter`, `eventSource`...). That is why drop-in extension compatibility is hard (section 10).

**Vibely** (ST's `vibely` branch). Tool calling, MCP servers with per-tool permission (always / ask / off), skills, the model asking the user questions mid-reply, and an extension library that states whether an extension contacts servers, costs money or changes chats. Lessons: tool calls and tool results must be message parts from day one, and an extension catalog with declared capabilities maps onto a sandboxed permission model.

**TauriTavern** (AGPL-3.0, about 2,700 stars, the largest Rust project in this space). Keeps ST's frontend unchanged (synced to 1.19.1) and rewrites the Node backend in Rust, shipping native apps for Windows, macOS, Linux, Android and iOS. That buys full UI extension compatibility, but it keeps ST's client-owned state model, so lost replies and stale overwrites stay. It shows real demand for "ST without Node" and for native mobile builds. RustyTavern takes the other path on purpose: own frontend, server-owned state.

A closer review (section 2.1) found how it works: data stays in ST's file layout, the frontend still sends the whole chat to save (with temp file, fsync and rename), and its sync copies whole files between devices by size and modified time, with no record merge. So the lost-reply and stale-overwrite problems remain, and its "prefer newer" sync depends on device clocks. It has many good ideas, listed below and added to `FEATURES.md` section 15.

### 2.1 TauriTavern review: lessons we apply

- **Count work, not time, in performance tests.** They track allocations, layouts, style recalcs, IPC bytes and disk bytes, and fail CI on a change over 10% against the previous run, with heavy fixtures (200 lore entries with one of 100k characters, a card with 2M characters of embedded lore, a 41,000-message chat). Results they got: incremental streaming render cut a 90k-character reply from 76 s to 11 s of main-thread time; thumbnails in lists cut RAM from 1.8 GB to 0.24 GB for 186 cards; a 41,000-message chat opened on Android in 3.9 s instead of over 10 s. We adopt the method and the fixture types, but with a committed baseline, 2% thresholds and fixed budgets to stop slow creep (section 12, SYS-14).
- **Virtualize the chat list from day one with a renderer lifecycle contract.** Adding virtualization later caused scroll jumps and iOS crashes with extension renderers (their issues #235, #341). Heavy HTML card renderers need resource budgets (#476: WebView2 CPU burn).
- **Round-trip JSON exactly.** Cards lost key order through serde (#263). We keep the original card JSON bytes and only write a new serialization when the user edits (SYS-13).
- **Security for user-entered endpoints.** Any extension could reach `custom_url` and proxies (SSRF, #184). On a multi-user server this matters more: per-origin approval and an admin allowlist (SYS-15). Send `Referrer-Policy: no-referrer`, or hotlinked card images return 403 (#350).
- **KoboldCpp keeps generating after the client disconnects**; cancel must call its abort endpoint (GEN-12).
- **KoboldCpp can stream its previous reply, from any chat, as the new one** when the new one is slow to begin. It then holds the connection open instead of closing it. `rt-gen/src/kobold.rs` holds back a reply that arrives in one piece until the connection closes, and asks again if it does not (#767).
- **Mobile WebViews**: apply the keyboard height once rather than per animation frame (iOS restyles the whole page on every resize), only width changes should trigger layout, avoid `modulepreload`, and Android WebView cannot return 3xx (so no 304s inside a native Android shell).
- **Safe mode** after repeated failed starts, and settings snapshots you can restore (SYS-11).
- **Fail loudly**: explicit error codes, and a tool call or request whose outcome is unknown is recorded as "may have run" and never retried automatically.
- **Caching caveat**: they rejected `immutable` caching because outside tools write into the data folder. Ours is safe because images are content-addressed blobs that only the server writes; the drop folder and PNG library folder are inputs that get imported, never served directly.

**SebastianElvis/rustytavern** (Apache-2.0, terminal app + library, SQLite). Ideas to borrow: messages as a tree (`parent_id`), an `idempotency_key` on generations, a lease/fence so two writers cannot both commit. No web UI or mobile.

**0xSAW/RustyTavern** (Tauri desktop-first, vanilla JS, ST file layout). Copies ST's data model, so it inherits its overwrite and lost-reply problems; browser mode is a thin add-on.

**Other frontends.** RisuAI (GPL-3.0): asset-heavy cards (CHARX), Lua triggers, emotion images, built-in memory. Agnai (AGPL-3.0): multi-user and multi-bot from the start. Otaku (AGPL-3.0): mobile-optimized web UI with minimal setup. LettuceAI (AGPL-3.0): native apps, long-term memory, many providers. Luker: an ST fork focused on power-user fixes. Their features feed `FEATURES.md`; no code is taken.

**MemoryBooks** by Aiko Hanasaki (AGPL-3.0-only). The inspiration for the memory module. RustyTavern implements its own design from the feature set, with no code port, and credits Aiko in the docs and the app (section 7).

**Your plugins.** Stream Keeper proves server-owned generation (replay from byte offset, job survives the reader). Tag Merger is more than a merge button: saved merge/delete rules re-applied on every import, a co-occurrence cannot-link that stops clusters chaining, optional LLM verification, rare-tag cleanup, find-by-text/regex and find-by-example. Botbooru Bridge is an import inbox with dedupe against the library and pacing. All three become core modules.

## 3. System overview

```
 Desktop window (same binary)          rustytavern (one binary)
 +------------------------+           +----------------------------------------------+
 | WebView, in-app tabs   |<--+       | HTTP API (axum)        Auth, sessions        |
 +------------------------+   |       |----------------------------------------------|
 Phone / other browsers       +------>| Chat service   Generation queue and jobs     |
 +------------------------+   |       | Prompt builder World Info / Memory pipeline  |
 | Svelte UI (PWA)        |<--+       | Groups         Library (sources, versions)   |
 | IndexedDB op queue     |           | Tags           Extension host (WASM), MCP    |
 +------------------------+           | Scheduler      Folder watcher (drop folder)  |
                                      |----------------------------------------------|
 Userscript / button on               | SQLite (WAL) | Blob store | JSONL mirror (opt)|
 Botbooru, Chub ---- inbox API ------>+----------------------------------------------+
                                            |                        |
                                     LLM backends            Botbooru, Chub, embedder
```

## 4. Storage

### 4.1 Characters stay PNG

Users import and export PNG cards, and a downloaded card is a normal PNG. Internally a card is split in two (details in 11.4):

- the **image** (the PNG with the `chara`/`ccv3` text chunks removed), stored once by content hash in `data/blobs/`;
- the **card JSON**, stored as versions in SQLite.

Export splices the JSON back into the PNG as a `tEXt` chunk: a byte copy plus one chunk, no re-encode, fast even for 30 MB APNGs.

**Copy-paste into a folder still works.** Each user has a watched **drop folder** (`data/<user>/drop/`). Any PNG, JSON or CHARX copied there is imported automatically (same duplicate check and tag rules as any import), then moved to `drop/imported/` or deleted, per setting. Dropping a card that matches an existing character (same source id, or same name and creator) becomes a pending update for that character instead of a duplicate.

Optional **PNG folder mirror** (LIB-14, off by default, since it doubles disk use): keeps a plain PNG of each character's current version in `data/<user>/characters/`, or in a folder an admin picks, for people who want to browse or back up cards as files. It is built like the JSONL destination (4.2): triggers log every change in the `outbox` in the same transaction, and a background writer brings the folder in line, then clears the log.

- **Output only.** Nothing is read back, so the folder may not be a drop folder or lie inside one. To change a card from a file, drop it in the drop folder.
- **Only its own files.** `card_files` holds the path and content hash of each file written, recorded before the disk is touched. A file is replaced or removed only while its contents still match; anything else is left alone and the card is written as `Name (2).png`.
- **A missing folder is never made again by the writer**, only by pressing Start: on an unplugged drive, making it would fill the disk below.

### 4.2 Chats: SQLite, with an optional JSONL destination

Your data: 562 chat files, 60 MB total, the largest 1.2 MB. Size is not the issue; write patterns and concurrency are.

| | JSONL per chat (ST today) | SQLite (WAL mode) |
|---|---|---|
| Human readable / hand-editable | Yes | No (needs export or a viewer) |
| Diff and git friendly | Yes | No |
| ST interop | Native | Import/export needed |
| Save cost | Rewrite whole file per change, or an append-only log you must compact | One row insert/update |
| Streaming tokens to disk every ~250 ms | Painful | Cheap row update |
| Atomic multi-step change (swipe + metadata + memory link) | No | Transactions |
| Revisions for sync conflict checks | Must build by hand | A column plus `WHERE rev = ?` |
| "Recent chats", search across chats | Read every file | Index, FTS5 full-text search |
| Crash safety | Torn write loses one file | WAL is crash-safe; one file to protect, so backups matter |
| Backup | Copy folder | `VACUUM INTO` snapshot while running |

**Decided: SQLite is the source of truth.** You asked whether we could offer JSONL with a WAL as well, or write to both. Yes, as a **second destination**, built so the two never disagree:

- Every chat change is committed to SQLite together with an entry in an `outbox` table, in the same transaction. That outbox is the write-ahead log for the JSONL side.
- A background writer drains the outbox and writes ST-compatible `.jsonl` files (temp file, fsync, rename, so a file is never half-written). If the app crashes, the outbox still holds the pending writes and the writer catches up on restart. The JSONL side lags by seconds at most and never loses a change.
- Off by default; a per-user setting turns it on and picks the folder. Pointing it at an ST data folder gives live interop: ST can open the chats RustyTavern writes.

Why not JSONL as an equal primary: two primaries that can each take writes will eventually disagree, and then one silently wins. With one source of truth and a log-fed mirror, the order of changes is always clear. Reading hand-edited JSONL back is a separate, explicit "re-import this file" action (open question 5).

### 4.3 Data layout

```
data/
  rustytavern.db          SQLite, WAL mode
  server.lock             held by the one server that uses this folder
  blobs/ab/cd/<blake3>    card images and attachments, content-addressed
  thumbs/<blake3>.webp    thumbnails, keyed by image hash
  archive/                archived old image versions (11.4)
  backups/                rotating VACUUM INTO snapshots
  incoming/               copies from another server while they download
  <user>/drop/            watched drop folder
  <user>/characters/      optional PNG folder mirror (or a folder you choose)
  <user>/chats/           optional JSONL destination (or a folder you choose)
config.toml
```

`data/` stands for the data folder. `--data-dir` wins, then `RUSTYTAVERN_DATA_DIR`. Without them it is `data` in the start folder when that holds a library, which is where versions up to 0.6.0 put it, and otherwise a folder per user: `%LOCALAPPDATA%\RustyTavern`, `~/Library/Application Support/RustyTavern`, or `$XDG_DATA_HOME/rustytavern` (`~/.local/share/rustytavern`). So starting from another folder never looks like lost chats (#1311). An old library is never moved by itself. If `./data` cannot be read, the start fails instead of opening an empty library, and one that is there without a library is named in the log. Docker and the Android app name their own folder.

One server uses a data folder at a time (#1321): a starting server takes every running job for a leftover of a crash, so a second one would cut off the first one's replies. A server locks `server.lock` before it counts the start or opens the database, and keeps the lock until its database is closed. The system drops it when the process dies. A start waits up to 7 seconds for a server that is still stopping, and then fails and names the folder. Commands such as `user` and `import-st` do not take the lock. A drive without locks gets a warning in the log, not a failed start.

### 4.4 Core tables (sketch)

- `users` (id, handle, password_hash argon2, role)
- `characters` (id, user_id, current_version_id, follow_policy, favorite, created_at)
- `card_versions` (id, character_id, parent_version_id, image_hash, card_json zstd, card_hash, source_ref, created_at, reason)
- `sources` (character_id, kind botbooru|chub|url|file, remote_id, url, last_checked, check_interval, remote_hash, update_mode)
- `chats` (id, user_id, kind solo|group, card_version pins, title, rev, head_message_id, updated_at)
- `chat_members` (chat_id, character_id, card_version_id, joined_at_message_id, left_at_message_id, muted, talk_weight)
- `chat_folders`, `chat_collections` (id, user_id, name, rev, deleted_at), `chat_places` (chat_id, folder_id, rev) and `chat_collection_items` (chat_id, collection_id). A chat's place has its own revision, so filing it never conflicts with a reply being written and does not count as activity
- `character_collections`, `character_places` (character_id, rev), `character_collection_items` and `character_notes` (character_id, text, rev). Collections and the private note are the user's, not the card's: they have their own revisions, and no export reads them
- `messages` (id, chat_id, parent_id, author kind user|character|system|narrator, author_id, rev, status draft|queued|streaming|complete|interrupted|error, active_swipe, extra JSON, failed_swipes JSON). `status` is about the last job only, so `failed_swipes` names the alternate replies that failed. Search by meaning leaves out those and prepares the others. A Continue that is cut off without text changes nothing there, and an edit of the text by the user takes the reply off the list. It is null or empty when none failed. Null with the status `error` means that it is not known which one did; then the message is left out whole
- `message_parts` (message_id, swipe_index, idx, kind text|reasoning|tool_call|tool_result|image, content)
- `message_vectors` (search_id, piece, model, start, end, last, vector): search by meaning, for users who turned it on. A text is split into pieces the model reads whole (at most 126 tokens, about 80 words), each with its own vector, because one vector for a long message misses its end. A message is as close as its closest piece. Piece -1 is the one vector a message had before it had pieces. It is still searched, does not count as indexed, and goes when the message is indexed again. The table is made from the text and can be dropped and built again
- `generations` (id, chat_id or null, message_id, connection_id, kind, owner, label, position, priority, request JSON, status, output, timings, error, detail JSON, used_at). `kind` and `status` have no `CHECK`: a new kind of job is a change in the engine, not a table rebuild
- `api_servers` (id, user_id, kind, base_url, facts JSON) and `api_server_keys` (server_id, key): what connections to one server share. `facts` is what the last check found that holds for every model there. A server goes when its last connection is deleted for good
- `connections` (id, user_id, server_id, name, caps JSON, rev): a server and one of its models. `caps` is what holds for that model (name, context size, vision, tools). Settings, chats and replies point at these ids. They are the connection profiles of #1196. `removed_with` names the one they went to the trash with when a whole connection was removed: the trash shows those as one item, and restoring or purging takes all of them
- `tags`, `tag_aliases`, `tag_rules`, `entity_tags`, `tag_embeddings` (section 9)
- `memory_books`, `memory_entries`, `memory_jobs` (section 7)
- `settings` (scope, key, value JSON, rev)
- `ext_spaces` (user_id, extension, rev, bytes, deleted_at), `ext_values` (space_id, key, value, rev, expires_at), `ext_docs` (space_id, collection, key, text, meta, vector, rev) and its full-text index: extension storage (`docs/extension-storage.md`)
- `ops` (op_id, device_id, chat_id, applied_rev) for idempotent replays
- `outbox` (seq, kind, target, payload) for the JSONL destination and other mirrors

Swipes are parts on the same message; a removed one moves whole to `removed_swipes` and can be restored until the trash retention ends; branching uses `parent_id`, so "branch from here" is a new child, not a file copy.

### 4.5 Write path

One writer task owns the SQLite connection for writes; readers use a small pool. `journal_mode=WAL`, `synchronous=NORMAL` for streaming token flushes, `FULL` for commits of user actions. Migrations are numbered SQL files run at startup, with a snapshot taken before any migration.

## 5. Server-owned generation and the queue

ST today (confirmed in the source): the browser posts to `/api/backends/*/generate`, the server proxies the stream, and the reply only reaches disk when the browser later calls `/api/chats/save` with the full chat. If the connection drops, the server aborts the model call and nothing is saved.

**Flow:**

1. Client sends `POST /api/chats/{id}/generate {op_id, kind: new|swipe|continue|impersonate, speaker?, base_rev}`. The `op_id` makes retries attach to the same job.
2. Server creates the message row (`status=queued`) and a `generations` row **before** anything else, bumps `chat.rev`, then puts the job in the queue for that connection.
3. When the job starts, the server builds the prompt and calls the backend. Tokens are flushed to the message row every 250 ms or 2 KB. The model's thinking is saved the same way, in a part of its own before the text, and never goes back into a prompt. A place in a service's own queue (AI Horde) is only an event: the engine keeps it in memory while the job runs.
4. Every connected device and tab gets the stream over SSE: `GET /api/chats/{id}/events?since_rev=N&offset=M`, resuming from its last offset after a reconnect. Readers leaving never cancel the job.
5. On finish: `status=complete`, final text, token counts, timings. On error: `status=error`, partial text kept. A job that never reached the model and cannot be started because the store fails stays queued and is tried again after a wait; if the store refuses its start three times while it takes other writes, it ends as an error. A job whose end cannot be saved ends as an error. If even that cannot be saved, the queue goes on with other jobs, does not run this one again before a restart, and tries again after a wait to end it as it ended, with all of its text. Stop ends it too.
6. Cancel is an explicit `POST /api/generations/{id}/cancel`.

**Queue.** A local GPU usually serves one request at a time (KoboldCpp does), and you queue chats while you read others. So the queue is a first-class feature:

- One queue per connection, with a concurrency limit per connection (default 1 for KoboldCpp and Ollama, higher for cloud APIs). A KoboldCpp has one model at a time, so all connections and users with its address share one queue and its limit.
- A llama.cpp server started without a model is a router (#1198): it lists its models and loads the one a request names. The connection's model is in every request to it. Which models stay loaded and who waits for a place is up to the router: RustyTavern does not track that, and only warns on the Connections page when the profiles use more models than the router holds. The queue and its limit are per model, because the router can hold several. Only a loaded model tells its slots and the context of each, so the first job for a model asks for its `/props`, which loads it, and stays `queued` meanwhile. Later jobs know them and let the request for the reply load the model. That load can change them, so they are read again while the reply is written. `/props` gives the context of one slot, on a router and on a server with one model, so it is never divided by the slots (#1222). Background work starts on no other model of a router while a reply runs there, and steps aside when a reply needs a model that is not loaded. A wait for the router has no limit; Stop ends it. Checking a connection reads the list only, and a picked model that is gone stays picked until the user picks another.
- A KoboldCpp connection can pick a file of the admin folder (#1197). The job keeps the file it was queued with and stays `queued` while that model loads, so a restart runs it again. It loads only when nothing else runs on that address, and nothing else starts there until the model answers. The model name, context size and vision are then read again, before the prompt is built. A load that fails ends the job with an error; no other model writes the reply. KoboldCpp gives the name of the loaded model and not its file, so `model_loads` and `loaded_models` keep which file was asked for and which name came back. A `.gguf` has to come back under its own name. A config names no model, and after a failed load KoboldCpp comes back with the model it was started with and says nothing. So the first load of a config loads the start model before it, to compare the two: when they are the same it counts as failed. A KoboldCpp that does not list `initial_model` gives an error instead. A load that goes over the limit ends its job, and the next job uses the model if it came up since: what the start model was is kept with the load, and KoboldCpp's uptime tells that nobody started another one in between (#1212). While a job still waits for a config that it compares with the start model, the uptime tells the same, and a program that somebody started ends the job with an error (#1254), also while the start model loads (#1268). A config that was loaded before is not compared at first: when another model comes back, whoever started it, what the config loaded before is forgotten, and the start model and the config are loaded over it. Known limits: one that is started by hand within a minute of the request is not told apart. A KoboldCpp that takes more than a minute to start the program for one of these compared loads, of the start model or of the config, looks the same as one that somebody started, and ends the job with that error. And a config that comes back as the model it named last is taken for loaded, unless the start model was just loaded to compare. So when a config is edited to name another model, KoboldCpp is started with the old one, and its first load fails, the old model writes the reply. A check for this would refuse a config that KoboldCpp was also started with today. That does happen to such a config when somebody loads another model during its load: it is compared from then on, and the error says to pick the model KoboldCpp started with.
- You can send in several chats in a row; each shows "queued, position 2" and starts on its own.
- A queue panel lists jobs across all chats: reorder, cancel, bump to the top.
- A notification (in-app, desktop and optional web push) when a reply finishes in a chat you are not looking at, with an unread marker on its tab.
- A text job (kind `text`, `rt_engine::text`) asks the model for text that is not a chat reply: card review, the card creator, quiet prompts, extensions. It may have no chat, never changes one, and keeps its text on the job row until it is used (deleted a day later) or for 30 days. Priority: replies 0, a text job someone waits for -1, background -10; only background ones step aside for a reply. A feature queues it from its own route, which sets the owner.
- Background jobs (memory, tag verification, card watching with LLM checks) go in the same queue at low priority, so they never jump ahead of a chat reply.

Limits carried over from Stream Keeper: max bytes per job, a hard timeout for jobs nobody is watching.

## 6. Crash recovery, multi-device and multi-tab sync

### 6.1 Crash recovery

- On startup, any message still `streaming` becomes `interrupted` with its partial text; `queued` jobs go back in the queue. The UI offers Continue, Regenerate or Keep.
- Rotating `VACUUM INTO` snapshots, taken hourly only when user data changed (housekeeping writes such as a device's last-seen time do not count), and one before every migration or bulk operation. Defaults keep 24 hourly, 7 daily and 4 weekly copies within a 2 GB total; an admin changes all four on the admin page (server-wide `server_settings`). The size cap removes the oldest first but never the newest snapshot, the newest rotating one or the newest pre-migration one. Measured: a synthetic library of 2,382 cards and 80,000 messages is a 130 MB database, so each copy is about 130 MB.
- Destructive operations are soft deletes with a trash and a retention period.

### 6.2 Sync model

The server is the only copy that matters. Clients hold a cache.

- **Clients never upload a chat.** They send operations: `append_user_message`, `edit_message{message_id, base_rev}`, `select_swipe`, `delete_message{base_rev}`, `branch`, `generate`, `add_member`. A stale phone can at worst try to edit an old message, and that is rejected, not applied.
- Every chat has a monotonic `rev`; every message has its own `rev`.
- Edits carry the `rev` the client saw. If the message changed since, the server answers 409 with the current version and the UI offers: keep theirs, keep mine (as a new swipe), or merge by hand. Appends never conflict.
- Each op has an `op_id`, so retries are safe.
- On reconnect, `visibilitychange` (phone wakes) and network change, the client sends its last `rev` and gets the missing events.
- Unsent input is kept per tab in IndexedDB (and optionally on the server per device), so a half-typed message survives the browser being killed.
- Offline (SYS-07): user messages queue in IndexedDB with their `op_id`, over a reload, and apply in the order typed when the server is reachable. While one waits it can be edited or removed; its lane is held during the edit. Every tab loads the same queue, so the stored entry decides: a tab reads it before sending, and the tab that removes it after the answer asks for the reply. Messages that waited together get one reply, after the last. The server remembers an `op_id` for 30 days and marks the answer to a retried send `replayed`; if the text was edited after the try that got through, the client then edits the stored message. A refused message stays on the device with the reason until it is sent again or removed.

### 6.3 Tabs never unload

Switching tabs must not unload the character or lose data, in the desktop window and in a browser:

- All state is on the server, so a tab is only a view. Closing or reloading a tab loses nothing.
- In the desktop window, in-app tabs keep their chat view alive when hidden (no re-render, no refetch); long chats are virtualized so ten open tabs stay cheap.
- **Two tab modes, chosen in settings (decided):** *in-app tabs* (chats as tabs inside one page) or *browser tabs* (each chat in its own real browser tab, no tabs inside the page). Both are fully supported in a browser. The desktop window always uses in-app tabs, since it has no browser tabs. Browser-tab mode costs more memory because every browser tab loads its own copy of the page, so it stays lean: shared connection, shared caches, nothing loaded per tab that could be shared.
- All tabs of one client share one event connection (SharedWorker, BroadcastChannel fallback), so many open chats do not mean many sockets.
- Characters, presets and connections are cached once per client and updated by server events, not reloaded per tab.

### 6.4 Settings in several tabs never overwrite each other

In ST, model and response settings (connection, preset, samplers, max tokens, context size) are one global object that every tab holds in full and saves back whole. Two tabs means the last save wins, even for settings the other tab never touched. RustyTavern avoids this in four ways:

- **Settings have scopes.** User defaults, then the connection profile, then a named preset, then the character or group, then the chat. When the profile itself picks the preset, the profile's own values come after the preset's (#1196). A chat stores which connection and preset it uses, plus its own overrides. Picking a different preset in one tab changes that chat only; "make this the default" is a separate, explicit action.
- **Settings are saved per key, never as a whole object.** A change is an op such as `set{scope, key, value, base_rev}`. Two tabs that change different keys of the same preset both succeed. Changing the same key from a stale tab returns 409 and the tab shows "changed in another tab: keep theirs / use mine".
- **Every tab stays current.** A settings change is broadcast as an event, so other tabs showing the same preset update in place. Because no tab ever saves a full copy, a stale tab has nothing to write back.
- **Queued generations keep their settings.** When a generation is queued, the resolved settings are copied into its `generations.request` row, so editing a preset while three chats are waiting in the queue does not change replies already requested. A "regenerate with current settings" action is available.

Optional per-tab overrides (for example "try this temperature in this tab only") live in the tab's session and are never written to shared scopes unless the user saves them.

## 7. Memory

Inspired by the feature set of **MemoryBooks by Aiko Hanasaki** (credited in the README, the docs and the Memory books page). RustyTavern implements its own design; no code or prompts are ported.

Features to cover (detail in `FEATURES.md`): scene memories from a message range, automatic memories every N messages, catch-up over a long chat in chunks, topical clips (one evolving entry about a topic), consolidation tiers (scene to arc), side prompts / trackers, hiding summarized messages from the prompt, review before save, and recovery of interrupted runs.

**Design:**

- `memory_books` apply in one place, a chat, a character or a group, and a place can have several. `memory_entries` are rows with title, content, keywords, the message ranges they cover, tier, the entries they were made from, the connection and prompt used, and a content hash.
- **A memory (MEM-01)** is an entry with a book. It is always in the prompt, or in it when a keyword matches (`mode`). Each change that alters its title, text, keywords or ranges is a version that can be restored; its switches, order and place change without one. Deleted books and memories go to the trash, where a cleared summary never shows.
- **Which memories apply** (`rt_store::memory::books_for_prompt`): those of the chat's own books, its group's, and the character's who replies. One that covers messages of this chat applies only on a branch through its last covered message, and in a group only when it covers nothing the speaker may not know (GRP-07, the summary's rule). In every other chat a character's or group's memories apply, covering nothing there.
- **A memory stands in for its messages** when it is always on and made it into the prompt: those messages leave the history (setting `memory_hide`, on by default). One that waits for a keyword, is off, or did not fit the lore budget hides nothing. Like the summary, one that stands in for messages is kept at any depth, and the history makes room for it. The request inspector lists the ones left out for the budget or for what the speaker knows (`memories_left_out`).
- A memory of a range where messages were deleted before it was saved covers those that are left, and keeps the whole range in `tells_of`, so who may know it still depends on all of them (#1063). One combined from it takes that over as it was when the model read it, so also from a memory deleted for good before the draft is saved (#1086).
- Editing or deleting a covered message marks a memory `stale`, as for the summary; saving its text or ranges clears the mark. Hiding one marks nothing, since the text still tells what it said. Showing it again marks what was written while it was hidden (#864): `messages.hidden_rev` and `memory_entries.text_rev` hold the chat's revision at each, and where one is missing (imports, copies, older data) the mark is set. Restoring a version that covers other messages sets it, since changes to those were not noted. So does restoring a text written while a message was hidden that is shown again since (#967): showing it also notes this on each version in `memory_entry_versions` (`stale`, by its own `text_rev`). A change to a covered message (#1020), to one a fact or relationship was learned from, or to a memory that a combined one was made from (#1043) is noted on the versions too. When a chat is deleted for good its own books go too, and memories of it in other books keep their text and cover nothing.
- **Editing (MEM-01, #843):** the chat menu's Memories panel lists the books that apply to the chat, and Settings, Memory books lists them all. A text edit carries the revision it started from. A change to a switch or the order made elsewhere does not touch the text, so the editor moves on to that revision; another text is a conflict with both shown. Unsaved text is kept on the device like any other draft. Token counts use the estimate of `rt_prompt::estimate_tokens`.
- **Scene memories (MEM-02, #87):** the user selects messages and the model writes a memory of everything from the first to the last, as a `text` job of `core:memory` at reply priority. It reads the visible messages and up to three memories just before them in the same book. What was asked (range, book, prompt) and a fingerprint of the messages as they were read are in the job's `detail`, so there is no table for drafts. A range that does not fit the context is refused before anything is sent, with how many messages would fit.
- **A memory draft** is a finished `core:memory` job with text that was not used yet. The answer stays on the job as the model wrote it and is read into title, keywords and text when shown (`rt_core::scene_memory`); an answer in another form is all text. Any number can wait, and cleanup leaves them alone. Saving one makes the memory and marks the job used in the same write. It saves nothing and says so when the messages no longer match the fingerprint or another memory of the book covers some of them, unless the user goes ahead. "Write again" queues a new job; the old draft gives way only when that one is written to its end, so one that was stopped, failed, or was cut off by a restart or the token limit waits beside it and says what happened. The chat's own book is made on the first save, so a discarded draft leaves none behind. The user's changes to a draft stay on the device until saved. Settings: `memory_prompt`, `memory_connection`, `memory_max_tokens`.
- **Combining (MEM-07, #92):** the user picks two or more memories of one book and the model writes one of the next tier (scene, arc, then a number), as the same kind of job and draft with the prompt `memory_combine_prompt`. Saving it stores the memories it was made from (`made_from`) and turns them off in the same write; `turned_off` notes which were on, so undoing turns on just those and moves the combined memory to the trash, off. It covers exactly the messages those covered, so one between them that none covered stays in the prompt. The ones it was made from stay in the book, are shown inside it, and can be part of one memory at a time. They stay in its book while it is on (#869): moving it to another book, or turning it on, takes them along through every tier, also those in the trash, and moving one of them alone is refused. One that is on elsewhere stays there, and so does one that is on when a combined memory that is off moves. One that was in the trash with another book can come back there; moving the combined memory brings it along. An edit to one marks everything made from it `stale`. All must cover messages of one chat and one branch, or none.
- **Topics (MEM-06, #91):** an entry of kind `topic` is one text about what its title names, such as a promise or a place. The model writes it from the scene memories of its book (tier 1, on or turned off by combining, and not on another branch of the chat) as the same kind of job and draft. It covers no messages, so it hides none and follows no branch, starts in keyword mode and cannot be combined. `made_from` holds every memory its text was written from with the revision read. "Update", only ever by hand, sends the entry and the memories that are not in that list or have another title or text since (`rt_store::memory::topic::unread`); with none it makes no job. Memories that do not fit are left out from the end of the book's order and stay unread. Its draft shows the changes to the current text and is saved with the entry's `base_rev`; when the entry got another text since the model read it, saving asks first. A restored version brings its own list back, so the next update reads what came after it. An answer that the memories hold nothing about the topic saves nothing; when some had no room, the user can go on to those. Discarding a draft of an update that found nothing adds what it read to `made_from`, without a version, so it is not read again. The entry is `stale` while a memory in that list that is in use has another text. In a group, an entry is left out for a speaker who may not know a message that its text tells of (GRP-07): the entry and its versions keep the ranges of the memories it was written from (`tells_of`, in `extra`), so this holds when such a memory is changed or gone, and in copies. It also holds when that message was deleted from the end of the chat or is on another branch, since the entry is used on every branch and tells of it on all of them (#1060). Those who were there still get it.
- **Facts and relationships (MEM-08, #93):** an entry of kind `fact` or `relationship` is one sentence (at most 500 characters) about one character (`character_id`, in `extra`). The title of a relationship is whom it is with. It covers no messages, is always on, and has no keywords or place of its own; turning it off leaves it out. Those that apply go into the prompt of that character's replies as one block (`lore::Entry::block`), and the lore budget drops them one at a time. A new one goes into the book of the chat it was learned in, so it stays in that story; the user can move it to the character's own book, where it counts in every chat with them. `tells_of` holds the messages it was learned from. In this chat it counts only on a branch with all of them, and for a group member with limited knowledge (GRP-07) only if they were there for all of them. When one is edited or deleted the item is `stale`. An item can end at a message (`ended`, in `extra`): it does not count on a branch with that message and goes on counting on the others, so what happens on one branch takes nothing from another. For a member with limited knowledge an end at a message they were not there for does not count either: they keep the old item, and do not get what replaced it. When the model named no message, the end is at the last one read and keeps the others (`End::read`), and it counts for such a member only if they were there for all of them (#1049). In other chats an ended item does not count, so one alone cannot move to another book. The user can take an end back. A copy of a chat keeps all of this, also one up to a message, since deleted messages go along (#1059). An item from a message that is not in the copy stays behind, and an end at one has not come yet there. "Find facts" is a `text` job of `core:memory` about one character and a range: it reads the messages that character knows of, each with a number, and what is noted about them. Its answer is a list of proposals (`rt_core::facts`), and nothing is stored before the user accepts one, each on its own. A proposal to change or remove an item names the revision the model read, so accepting it after another change, or after the item left the chat's own book, is a conflict. Accepting it ends the item at the message the proposal names, or at the last one read; a change also adds the new text as another item. It can only name items in the chat's own books: one story does not change what holds in all of them. What was accepted and dismissed is in the job's `detail`, and the draft is done with once none is open.
- **Trackers (MEM-09, #94):** a tracker is the user's own list of fields (`trackers`): text, a number with a range, a list, or one set of fields per character. `rt_core::tracker` has the ones to start from, the checks, the request and how an answer is read. A field has an id that stays when it is renamed, and states store values by it. A chat turns trackers on (`chat_trackers`); all are off by default. They are no memory entries: a state is short, replaced all the time and never picked by keyword.
- **A tracker's state** (`tracker_states`) belongs to one alternate reply of a message. What counts on a branch is the newest state on the path to its end, each message with the reply it shows, so another swipe or branch has its own without anything being recomputed. Deleting a message takes its state out of view and restoring brings it back; a removed alternate reply keeps its states in `removed_swipes`. A row holds what the model wrote (`value`) and what a person made of it (`edited`), which counts. An edit is stored at the last message and the reply it shows, also when the state on screen is of an earlier one, so no other branch or reply gets it. It names the state it was made to, and is a conflict when another one counts by now. Until a model has read up to an edited message, that row (`text_hash` is empty) counts as the person's changes on top of the state before it: what an update writes further up shows through where they changed nothing (`Row::stands`), and the next update still reads every message no model has read. The `rev` a client gets covers every row such a state is made of, so an edit made to values that have changed since is a conflict. When a message is read again, the model starts from the state before it with the person's changes on top (`Row::start`), so what the message did is not counted twice. That holds too when no state stands before the message, or that state lacks a character: the character stays listed by name, with only the values the person changed. The answer counts also where the person had changed the same: a value the model changed too, a character it drops, or one it lists although they had taken it out. What they had there is kept in `dropped`, and every next reading starts from it again, until they change it once more.
- **An update** is a `text` job of `core:tracker` for the trackers of the chat that have read up to the same message. Others that are behind get their own job after it, so that no model counts what happens in a message twice; one that was not asked about the newest message yet goes before one that was, so a tracker that keeps failing holds up nobody. After a reply it is queued at background priority once `tracker_every` messages (1 by default, 0 for only by hand) came after the last state or the last try, never for a reply that broke off and never at a service that wants a person to start each request. It reads the messages since the last state, the newest ones when not all fit, and answers with only what changes, by name. While a tracker has no state on the branch, its fields for characters start with the names of the members still in the chat and the user, if those are 20 or fewer. Later no name is added, so one that was taken out stays out. Characters that an answer puts right under the tracker's name go into its field for characters, if it has exactly one. The job keeps the state it started from. When it ends, its answer is merged in the same write with what a person edited meanwhile, and the edit wins. When the message had a state already, the job also keeps that one, which was on screen: whatever differs from it by now was edited, also when that is the value the job started from. An answer that does not fit the fields changes nothing for that tracker: the job ends as failed and says why, and is not repeated for the same message until somebody asks. A tracker missing from an answer that stopped at its token limit has failed too. Turning a tracker off or deleting it cancels a waiting update that no other tracker needs. After a restart an update starts over, since it leaves nothing half done.
- **In the prompt** the latest state of each tracker goes in as a system message at `tracker_depth` (1 by default, before the last message; `tracker_in_prompt` turns it off), labeled for the inspector. A group member who may not know everything up to the state's message does not get it. Other settings: `tracker_connection`, `tracker_max_tokens`. The values for all chats are on the Long chats page, next to those of the summary and memories; Memory books lists only the books. A chat can have its own value of each, set in its tracker panel; `tracker_connection` set to `"chat"` there means the connection the chat replies with. API: `rt-server/src/trackers.rs`.
- **The tracker panel** (#855) opens from the chat menu, beside the chat where 780 px fit and as a sheet elsewhere. Values are edited in place and saved together per tracker, only the ones that were typed. Each typed value remembers what it was typed over, so a state changed by the model, another device or another reply is a conflict only for a value both changed. What is typed stays on the device until it is saved or discarded.
- **Where a combined memory does not apply** (a branch without its last message, a group member who may not know all of it) the ones it turned off are used instead, each by its own rule and through every tier (`ForPrompt::instead`). It covers what its sources covered when the model read them, also those deleted before it was saved, since its text tells of them. Deleting it hands over to its sources as undo does, but one that was off leaves them as they are. Restoring it takes over again, or brings it back turned off when what it tells of is in the prompt some other way by then, or one it was made from is on in another book: through another memory in use, or because one of its sources was itself taken apart. A combined memory the lore budget has no room for gives way in the same way (#870): the entries are matched again with its sources in its place, one tier at a time, so each source competes for the budget by its own order. The inspector lists the combined memory as left out, and each source that did not fit either. A chat copy that ends before it uses its sources.
- A copy of a chat gets copies of the chat's own books, with the memories whose messages were all copied. A copy up to a message has the deleted messages above it too, still deleted, so it can tell what a group member missed as the chat does (#1059). A text can also tell of messages beside that path, deleted from the end of the chat before the next one was written (#1063). The copy gets those as deleted messages as well, also when one was restored since, because the branch it is on is not part of the copy. An entry about a topic can tell of all that comes after the end of the copy, which the copy must not get. Of that it gets only a few messages, as deleted ones, that say who missed something: of each run of messages down to one the entry tells of, the first that each set of members was there for and the last such that the entry tells of (#1060, `stand_ins`). A memory with no messages left has nothing that says where in the chat it belongs, so what it tells of does (#1165). When any of that comes after the end of the copy, with a message in between or itself there again, the memory stays behind like one that covers later messages. A combined memory that goes along then hands over to what the one left behind was made from. Messages deleted right after the end do not count as later. Otherwise it goes along, as the chat uses it on every branch, and the copy gets only a few of the messages it tells of beside the path, as for a topic. The same goes for a combined memory that still covers messages but was made from such a memory (#1238), and it stays behind with any memory it was made from that does so because of what it tells of, also one in the trash, through every tier (#1260). Before such a memory is deleted for good, those combined from it mark what it told of that way, also in their older texts, so they go on staying behind (#1255, `combine::before_purge`). A copy of a chat, here or on another server, does the same for each memory it was made from that gets no copy, because it is in the trash or in a book that both chats share (#1260). What a memory tells of right after the messages it covers, because they were deleted before it was saved, never leaves it behind, also when they are back.
- Memories feed the **same** World Info engine as lorebooks (shared activation, depth, order, budget, book priority), and a book can be exported as an ST lorebook.
- Lorebooks have a scope and a priority (PRM-09). Global books are the `lorebooks` setting; a book can also be attached to a character, a group or a chat (`lorebook_links`, one row per book and scope, with its own revision) and then applies only there, and a chat can turn off a book that would otherwise apply. Each book has a priority, which an attachment can replace for its scope. When the lore budget is short, entries of higher priority books are kept first and the entry rules decide inside a book. The rules are pure functions in `rt-prompt` (`lore::resolve_books`, `lore::activate`). A card's embedded book is not a stored book and is not affected.
- Several entries can be moved or copied to another book in one operation that carries both books' revisions (PRM-12). An entry lives inside its book's document, so a deleted one is kept whole in `lore_entry_trash` and shows in the trash like any other record.
- "Hide summarized messages" is a prompt-builder rule ("exclude messages covered by an entry"), not a flag written into the chat.
- The first entry kind is the chat summary (SUM-01): one running summary per chat in `memory_entries` (kind `summary`, no book), covering the path from the first message to `last_message_id`, with every revision kept in `memory_entry_versions`. `rt_prompt::summary::apply` leaves the covered messages out (setting `summary_hide`, on by default) and places the summary before the history or at `summary_depth` (`summary_position`), wrapped in `summary_template`. It applies only on a branch that passes through its last covered message. Editing or deleting a covered message marks it `stale`. Regenerating or continuing one does so when the job ends or is interrupted, if it wrote text (#1071, #1072); a copy of the chat made before that is marked when it is made. The text never changes on its own. An update builds on the old text and does not read the covered messages again, so it keeps the mark (#966); saving the text by hand clears it. When its last covered message was deleted, such a save covers up to the live message before it (#1030). When none is left and the summary was cleared, it covers what a first one written by hand would (#1054). The text can still tell of what was deleted, so those messages are kept in `tells_of` (in `extra`, #1063), also when a draft is accepted after such a delete. Later saves and updates keep them; only Clear and then Summarize starts without them. Restoring a text from before a covered message was edited, deleted or got another swipe (#1051), or one written while a message was hidden that is shown again since (#1019), marks the summary. This is noted on each version, as for a memory. Copies of a chat keep it only when the copy includes that message.
- The model writes the summary as a `summary` job in the generations queue (SUM-02). A job the user asks for runs at reply priority and beside the chat's reply, not behind it. It reads the summary so far plus the visible messages after it, oldest first, as many as fit the connection's context (`rt_prompt::summary::plan`); the job records how far it got (`summary_to`, `summary_left`) so running it again continues. Its text is a draft (`generations.draft`) the user edits, accepts with the summary's base revision (a new `generated` revision) or discards; an interrupted or stopped job keeps its partial text as a draft. Settings: `summary_prompt`, `summary_connection`, `summary_max_tokens`.
- `summary_keep_recent` (0 by default) leaves that many of the newest visible messages out of the summary, so the model still gets them in full. Automatic updates and Summarize stop before them, and they do not count toward the automatic rules. "Summarize up to here" covers exactly the message picked.
- `history_keep_newest` (1 by default, never less) keeps that many of the newest messages in the prompt even when the summary or a memory covers them, so the model always sees what it answers (#854). It counts the messages the model would get: hidden ones, and those the speaker may not know, are not counted or brought back. The context limit still drops the oldest first. `summary_keep_recent` is about what a new summary reads; this is about what the prompt leaves out.
- Every summary setting and `history_keep_newest` has a value for all chats (user scope, the Long chats page) that a chat can override in its Summary panel (chat scope). The value in use is resolved when it is needed, so a new value for all chats reaches every chat that has none of its own, and clearing the chat's value brings it back. A chat that picks the same value as all chats still has its own. `summary_connection` is a connection id; a chat stores `"chat"` to use the connection it replies with when all chats have another.
- Catch-up (MEM-05, inspired by MemoryBooks): `generate` with `catch_up: true` keeps going until every message up to the target is covered. Each chunk is its own job; one that finishes with messages left queues the next in the same write (`summary_from` points back, later chunks run at background priority, so replies go first between chunks) and opens no draft. Each chunk reads the previous chunk's text as the summary so far, and only the last opens a draft, so the old summary stays the current revision until the user accepts. A later chunk that is stopped or fails drops its partial text and reopens the last finished chunk's draft; a restart puts a running chunk back in the queue, so nothing finished is repeated. A summary changed during the run stops it at the next chunk. So does a chunk the token limit cut off: nothing builds on it. A later one fails like any other, a first one opens as a draft marked `cut`.
- The summary can update by itself (MEM-03). Per-key settings `summary_auto_every` (new visible messages) and `summary_auto_idle` (quiet minutes), both off by default, are checked every 30 s and when a reply ends, only for chats whose newest message is under a day old (plus the idle delay), so turning them on or importing old chats queues nothing. The job is queued at `BACKGROUND_PRIORITY` (below replies); when a reply waits for its connection, the engine aborts the running background summary and puts it back in the queue to start over. Messages up to the last automatic job's target never count again, so a failed or discarded update waits for N more messages instead of looping; an accepted one counts from the last message it reached, so what did not fit in its request is picked up next. A draft that waits for review holds back every later automatic update, so the chat says so above the message box, as it does when an update failed. Nothing is queued when the summary would go to NovelAI, which asks that a person starts each request; manual summaries still work there. `summary_auto_save` saves the draft from the revision the job started with; if the summary changed meanwhile, or the token limit cut the draft off (`cut`), it stays open for review.
- While Summary is switched off in the prompt order (PRM-18), no summary is sent and its messages are, and automatic updates pause: nothing is queued, and the first one after it is on again starts on what was missed. `summary_auto_when_off` keeps them going. A summary asked for by hand always works.
- All memory work runs as low-priority jobs in the generation queue: durable, resumable after restart, cancelable, visible in the queue panel. Job state has a retention policy, so a settings file can never grow from leftover checkpoints (the problem your PR #85 fixed in MemoryBooks).
- Catch-up runs strictly ordered chunks, builds each prompt after the previous save, checks the target's content hash before saving, and skips chunks that report insufficient data (the behavior you designed in PR #84).
- Each memory task can use its own connection (a small local model for summaries).
- Review modes per trigger: auto-save, or hold drafts for review.

**Recalling earlier messages (MEM-12, #189):** with `recall_earlier` on (off by default; a chat can have its own), a reply also gets excerpts of earlier messages whose words come up again.

- **The query** is the newest user message, with the reply before it at half the weight. Common words are dropped (a list for English, and whatever more than an eighth of the messages have; of a name or another telling word, messages in the prompt do not count, and `eager` allows a fifth), and the 12 that say the most are used. Any of them can match; the search page needs all of them.
- **What is enough of a match** does not depend on the other matches: ordinary prose shares words with nearly any long chat. Word lists for English, German, French and Spanish (`crates/rt-prompt/src/words`) say how much a word tells. Words of daily life ("door", "smile", "coffee") bring nothing back alone. An ordinary word ("ring", "sword") does in a message about little else, while it is rare in the chat and the prompt. Any other word, such as a name, needs a smaller part of what the message says, and two of them half of that. Other languages have no list, so each of their words needs as much as an ordinary one. The reply before needs two telling words and a quarter of it.
- **How eagerly** (`recall_level`; chosen by the owner on 2026-12-29) sets these parts. Measured on four English novels, 526 turns, with facts asked about at the end of longer and longer messages:

  | Level | A telling word needs | An ordinary one | Turns that recall | Names found in messages up to |
  |---|---|---|---|---|
  | `quiet` | 25% | 60% | 7% | about 24 words |
  | `balanced` (default) | 10% | 40% | 37% | about 60 words |
  | `eager` | 5% | 30% | 61% | every length tried (114 words) |

  A telling word also has to be rare: in at most 1 in 50, 40 or 20 of the messages outside the prompt, but at least 8, 12 or 24 of them count as few (#1011).
- **Looked through** are the messages of the shown branch, in their shown swipes, that the prompt does not have: those that did not fit, and those a summary or memory stands in for. Never hidden ones, nor in a group those the speaker was not there for (GRP-07). The prompt is built once to know what fits, then again with the block.
- **The texts themselves are looked through** (`rt_prompt::recall`), not the full-text index: a job has read the whole branch anyway, the index does not have names filled in or regex scripts applied, and it cannot split Chinese, Japanese and Korean into words. There each pair of characters counts as a word.
- **What goes in** is one system block right before the newest message, so a local model reads again only from there: per message its number, author and an excerpt of about 150 tokens around the match, in story order. At most `recall_messages` (4) and `recall_share` percent of the context (10). It gives up excerpts, and then itself, when it would cost more tokens of newer history than its share, or the message before the newest one. The same is checked again when tool results need room. The request inspector lists the messages and the words that matched (`recalled`).

## 8. Group chats (first usable version)

- A group chat has members (characters), each pinned to a card version, with per-member settings: muted, talk frequency, whether their card is in the prompt when they are not speaking.
- Turn order: natural (mentions and activation), list order, random, or manual ("who speaks next" picker); "send as" a member.
- **How a group opens (GRP-05).** The chat setting `group_greeting` picks every member's greeting, one member's, or text written for the group, told by the narrator. Alternates are swipes, and a card's `group_only_greetings` (V3) join them in groups only. While the greetings are all the chat holds, `POST /api/chats/{id}/greeting` replaces them (the old ones are soft-deleted); after that the opening is history. Greetings carry a mark in the message's `extra`, so a solo chat turned into a group is never mistaken for one.
- **Group scenario (GRP-05).** The chat setting `group_scenario` replaces every member's card scenario in the prompt; empty uses the cards.
- **Whose turn it is (#998).** Every reply by a character in a group ends its prompt with a short text that says to write only as the one whose turn it is, and that what the others said and did is theirs. When the user's newest message follows another character's and does not name the speaker (by any part of the name), it also says whom the message answers, unless a message between them is left out of the prompt. That is a guess, so the text puts it under "unless the message says otherwise": a nickname, a job or "both of you" can mean the speaker too. It says that the speaker is in the same place unless the messages show otherwise, and that they do not know what is whispered to someone else or said elsewhere (#1010). A preset that ends with the start of the reply keeps it last. It does not depend on the system prompt, the order of the parts or a preset, so none of them can take it away. A card's own scenario goes in as background, because it tells of the character alone with the user. It is not left out, because it can also say who the character is to the user. A character with a scenario of their own who has not written in the chat yet is also told that they have come to where the last character who wrote and the user are, unless the user's newest message says otherwise (#1008). When nobody else has written, or a message left out hides who wrote last, it names only the user. Messages always carry their author's name in a group, also with an instruct format that leaves names out.
- Per-member World Info.
- **Convert a solo chat to a group, keeping history.** "Add character to this chat" turns the chat into a group in place: the existing messages stay, are already attributed to the original character and the user, and the new member records the message where they joined (`joined_at_message_id`). Members can also leave, and the chat can be branched before the change.
- **Who was there (GRP-07).** Each message of a group chat lists the members in the chat when it was written (`message_presence`). One join and leave pair per member cannot describe branches or someone who left and came back; a list per message can, and a copy of the chat copies it. Solo chats keep no lists, and a message with no list counts as seen by everyone, so solo and imported history reads as before. When someone joins, messages without a list get one naming the members already there.
- **What a member knows.** A per-member setting (`chat_members.history`): `all` (the default, the whole chat), `present` (only messages they were there for) or `summary` (those, plus the chat summary of what came before they joined). A message's author always counts as there. The chat summary goes in only when it covers nothing the member may not know: in `present`, only messages they saw; in `summary`, also anything before their first message on this branch, but never a gap after it. The same rule decides on each memory and tracker. Hidden and deleted messages count, since a text can still tell of them (#851, #1029), also those deleted from the end of the chat, which no longer are on the branch (#1063; only for the texts that tell of them, where one the member saw also counts as their first message), but are not in the number of messages left out. A summary left out does not hide the messages it covers. World Info scans only the messages the member gets. The rule is pure (`rt_core::knowledge`); the request inspector shows what was left out and why.
- **Who hears a message (GRP-08, #1155).** The user can pick the members who hear a message, when sending it or later (`message_listeners`; no rows is everybody). It is a list of its own and not part of who was there, because it counts with every setting of a member. In the prompt of the others the message is replaced by a line that says who whispered to whom, without the words, so World Info, recall, scripts and image models never get them. The author always hears it, and the user hears everything. A reply is heard by those who heard every private message it can repeat: the one it answers, and the others since the speaker last wrote, as far as the speaker heard them. So another member answering first, or a public message in between, does not make it public. One who heard none of them has nothing to repeat, so everybody hears that reply. Writing a reply again or continuing it applies the same rule, and only ever takes listeners away, for all its alternates. A message no character wrote, such as the user's own, keeps its listeners when the model continues it (#1181): its prompt has only what every one of them heard, or what everybody did when all hear it. If a list changes after the prompt for any reply was built and before its job starts, the prompt is built again (#1242). A reply that is not finished can have the words already: it is being written, it asked about a tool, or the user edited its prompt. When a message it has the words of is made private, the reply is from then on only for those who still hear that message, and its speaker (#1252). A prompt that is still open in the inspector has no reply yet, so the preview says who heard what it was made from (`heard`), the client sends that back with the edited text, and the new reply follows the same rule (#1263). One that waits to continue or revise a text does not count, because that text was there before. The words can also come from a memory, which can tell of a message in another chat or of a later one. So a change to who hears one of those messages before the job starts also has the prompt built again. When it starts, the job notes what the memories in its prompt tell of, and a change after that narrows the unfinished reply in the same way (#1250). A character who heard a private message and has a memory of it can tell it to others: a reply with such a memory is not limited to those who heard the message, as long as the list did not change while it was written. The list of a reply in another chat names only members of that chat, and a solo chat gets none. When the model continues a text of the user and nobody on its list hears that message any more, it keeps its list, since an empty one would open it to everybody. Later changes do not carry over to replies that are there and are not written again. A change carries the message's revision.
- **What tells of a message somebody did not hear** is left out whole for them, whatever their setting: the chat summary, each memory (also one from another chat), each tracker state, and facts learned from it. Deleted messages count, as for who was there. An item that ended at such a message goes on counting for them. "Find facts" does not read what the character did not hear. Text jobs that get the chat's prompt, and extensions that read it, get only what everybody heard, since nobody knows whom the answer reaches. Text an extension places after a message that comes after the whisper is left out too; text it places at a depth is not, because nothing says what it was made from.
- **Lists stay.** Branches share the message, and a chat copy copies its list. A character on a list is not purged, since an empty list would make the message public. When the chat is purged, or a book is copied to another server without the chat, a memory of a message that somebody who gets it did not hear is turned off, also in the trash, because nothing says any more who heard it. A copy to another server with such a message has bundle version 2, so an older server refuses it instead of showing it to everybody.
- Memory books attach to the group, with per-member memories as an option.

## 9. Tags: controlled, configurable vocabulary

Ported in behavior from your Tag Merger and moved to the server, where tags belong.

**Model:**
- `tags`: canonical tags with kind (normal, folder, system), color, description.
- `tag_aliases`: variant name to canonical. Keys are normalized (NFKC, lowercase, separators stripped).
- `tag_rules`: `merge -> target` or `delete`, keyed by normalized name, followed through chains.
- Card tags are never rewritten inside the card JSON. The library shows the mapped result, so a card update that brings an old tag back is mapped again automatically.

**Vocabulary mode, configurable per user:**
- `open`: any tag is accepted; exact-collision folding and saved rules still apply.
- `suggest` (default): unknown tags are accepted and appear in a review inbox with a suggested canonical tag.
- `strict`: unknown tags go to the inbox and stay hidden until approved.

**Suggestions:**
1. Exact collisions (normalized key) always fold.
2. Singular/plural pairs are proposed, never auto-merged.
3. Embedding similarity (default threshold 0.80). **Default embedder is built in**: a small embedding model run in-process (candle or ONNX Runtime; candidates bge-small or a small Qwen3 embedding variant, chosen by benchmark on your 2,382-card tag set), downloaded on first use, so it works with no setup. Ollama, KoboldCpp and OpenAI-compatible embedding endpoints stay as options for bigger models. Embeddings are cached in `tag_embeddings` by model + text.

   **Customizable embedder (decided).** Three layers, so the built-in model can be tuned without retraining it:
   - *Base model*: built in by default, swappable for any supported model or endpoint.
   - *Personal adapter*: a small learned transform (a linear layer, kilobytes in size) applied on top of the base model's vectors. It trains in seconds on the CPU from your own decisions: every accepted merge is a "same" pair, every rejected suggestion and every co-occurrence cannot-link is a "different" pair. Suggestions improve as you review, and the adapter can be reset or exported. One adapter per base model.
   - *Full fine-tuning* (LoRA on the base model) is possible later for people with a GPU, but is not needed for tags.
4. Co-occurrence filter and cannot-link (default 0.10).
5. Optional LLM yes/no verification for borderline pairs (below 0.90), as a background job.
6. Union-find clustering, most-used tag wins.

Plus the manual tools: find by text/regex, find by example, rare-tag cleanup (folder tags excluded), bulk merge/delete with a snapshot first. Every merge or delete is saved as a rule and applied to future imports. The built-in embedder is also used for duplicate-character detection and semantic chat search.

## 10. Extensions

### 10.1 Why ST extensions cannot just drop in

ST UI extensions import internals directly from ST's frontend files and change its DOM with jQuery (your Tag Merger imports `tags`, `tag_map`, `eventSource`, `callGenericPopup`; Chat Cleaner imports `deleteCharacter`, `closeCurrentChat`, `groups`). Running them unchanged means recreating ST's frontend: its globals, DOM ids, events and its client-uploads-the-chat save model. TauriTavern does exactly that, and it is why it keeps ST's data problems. ST server plugins need Node, which RustyTavern does not have.

### 10.2 Plan (decided: new model first, then an interop layer)

1. **Popular extensions become built-in features.** The most used ST extensions are reviewed and their feature sets brought into core where they fit: memory, trackers, guided generation, character tools, lorebook helpers, chat organization, swipe management, translation, image generation, notifications and more. The list, with star counts and priorities, is in `FEATURES.md` section 7.
2. **New extension model.**
   - Server extensions: **WASM components** (wasmtime, WIT interfaces). They hook the pipeline (before prompt build, after generation, on import, scheduled jobs, own API routes). Capabilities are declared and granted by the user: network hosts allowed, storage namespace, data they can read or write. Language-neutral: Rust, TypeScript, Go, Python.
   - UI extensions: **TypeScript ES modules** against a typed SDK (`@rustytavern/sdk`): panels, settings pages, message actions, slash commands, renderers. They use the API, never globals, so the SDK can promise stability across minor versions.
   - **Declarative UI first.** The SDK's main way to add UI is a small set of described pieces (panel, section, button, toggle, slider, text input, select, list, message action, badge) that the host draws. The web UI draws them as HTML; a native UI could draw the same description with native widgets, so extensions written this way would work in both. Raw HTML and DOM access stay available as an escape hatch, but only in the web UI and only for trusted extensions (section 10.4). A shim that turns DOM calls into native widgets was considered and rejected: extensions also inject HTML and CSS, measure layout and rely on browser event behavior, so a full shim becomes a browser engine.
   - **MCP and tools** built in, with per-tool permissions (always / ask / off).
3. **ST interop API layer, versioned.** A separate compatibility package that implements a subset of ST's extension surface (`getContext()`, common events, `generateQuietPrompt`, slash command registration) on top of the SDK, versioned against ST releases (`st-compat@1.x` for ST 1.1x). Extensions that stay inside that surface work; a published list says which ones were tested. No promise beyond the list.

Always supported: importing data that ST extensions produced (MemoryBooks books, Quick Replies, regex scripts, World Info, presets, Tag Merger rules).

### 10.3 SillyTavern support as a module (decided 2026-12-21)

The owner asked whether SillyTavern support should be an extension instead of core.

What counts as "SillyTavern support" today: the `import-st` folder importer, ST chat JSONL import and export, the optional JSONL destination, ST preset, World Info, Quick Reply and regex formats, ST theme import, and later the `st-compat` layer (EXT-07). PNG cards (`chara`/`ccv3`) are the community card spec, not ST's, and stay core under every option (core rule 7).

| Option | For | Against |
|---|---|---|
| A. Keep it in core (today) | Nothing to build; fastest import; first-run "import my ST folder" just works | ST names and formats leak into core code and UI; nothing proves the extension API can carry real work |
| B. Real extension now (WASM server part, SDK UI part) | Cleanest split; dogfoods the API on the hardest case | The extension runtime does not exist until M4, so this blocks or waits; bulk import of 5 GB through host calls and capability grants is slower and adds risk to rule 6 (snapshot first, read only); a sandbox that may write every table is full trust anyway |
| C. Bundled module now, extension later | Same binary and speed as today; ST code sits behind one boundary that can be switched off; the boundary becomes the extension API's import/export/destination hooks, so moving it later is a port, not a rewrite | A boundary to design and keep; ST importers stay Rust, not WASM, until M4 |

**Decided: C.**

- `rt-interop` already holds the parsing. Route everything ST-specific through one `Interop` interface in the server: an *import source* (scan, preview, import into new records with a snapshot), an *export target* (card, chat, preset to a file) and a *mirror destination* (op-log subscriber, which the JSONL writer already is). RisuAI and Agnai (OPS-08) plug into the same interface.
- Ship it in the binary and on by default, so drop-in stays drop-in: first run still offers "import my SillyTavern folder". A Settings switch turns it off and hides every ST control (import-st, "Export for SillyTavern", JSONL destination, ST preset fields).
- `st-compat` (EXT-07) is JavaScript running ST UI extensions, so it is a real UI extension from the start: bundled, off by default, built on the SDK.
- At M4, the `Interop` interface is what the WASM extension API must be able to express. Porting the ST importer to a WASM extension is the test that the API is good enough; it moves only if it passes the perf budgets in section 12.

### 10.4 Trust, installation and ST targets (decided 2026-12-21, release 0.3)

A script served from the app's own address can do anything the signed-in user can, so a permission list only means something if the script is isolated.

| Kind | Runs in | Can reach |
|---|---|---|
| Sandboxed UI (default) | A hidden sandboxed frame with its own origin, talking to the app by messages | Only what the user granted; network goes through the server |
| Trusted UI (an admin turns it on) | The app page | Everything the user can |
| Server | WASM in wasmtime, with time and memory limits | Declared network hosts, its storage, granted data |

- The sandbox is proven in Chromium, WebView2, WebKitGTK and Servo (spike, `spikes/extension-sandbox/RESULTS.md`); Safari is an owner checkpoint. **Decided (2026-12-22, `docs/extension-sandbox.md`):** extension code runs in a worker inside the sandboxed frame, never in the frame's document, because a frame that owns a DOM can still reach the network (WebRTC in Chromium, prefetch and navigation in Servo). **Decided (2026-12-22): the raw-DOM escape hatch of section 10.2 is for trusted extensions only.** Calls go over a private message port with the protocol and permissions in that document, and the server checks grants again.
- **Server parts (built in 0.4, #121):** one WIT interface with one exported function and JSON inside, so a later version can add events and fields without breaking old components. A new instance for every call, limits on time and memory, and a pause after three failures in a row. Hooks after a reply, on import and on a schedule are rows written with the change they are about, and run at most once. Details: `docs/extensions.md` and `docs/extension-sandbox.md`.
- An admin installs extensions; each user turns them on and grants access.
- The SDK ships as 0.x in 0.3 and may break until the card creator has proved it.
- The catalog is a reviewed index file in a RustyTavern org repository, plus install by URL. Built in 0.4: the file is `catalog/extensions.json` in the main repository, so an entry is a pull request that the required checks also test. It holds each whole manifest and the SHA-256 of the module (`docs/extensions.md`).
- `st-compat` must run three extensions unmodified: Dice (tool and slash command), Objective (prompt injection, quiet prompts, events, chat metadata) and WTracker (message UI and stored data). They import SillyTavern modules by path and use its page element ids, so a `getContext()` subset is not enough: the layer also provides stand-in modules and page anchors, limited to what these three use. Off by default; an admin turns it on.
- `st-compat` runs sandboxed, not trusted (decided 2026-12-21 after the st-compat spike). Each ST extension runs in its own "island": a sandboxed frame with an opaque origin (`sandbox="allow-scripts"`, no `allow-same-origin`) and a strict CSP whose `connect-src` reaches only the island's static files, never `/api`. The stand-in modules and page anchors live inside the island and reach the app only through a broker that checks grants: the extension's own settings key, its own chat metadata key, its own `message.extra` key, quiet generations through the queue, prompt injection stored on the chat, and tools. `saveChat()` is turned into message operations by diffing, and any change outside the extension's own key is refused (core rule 1). The spike ran all three unmodified this way; their menus, settings, popups and per-message UI show in a SillyTavern pane beside the chat. Downloads are checked against a pinned hash and ST's `auto_update` is ignored. **Built (0.4):** `docs/st-extensions.md`. The stand-ins are in `web/src/st-host/`, not on top of the SDK, because an island is a page and an SDK extension a worker.

## 11. Character library

### 11.1 Sources

- **Botbooru** and **Chub**, public APIs first. A source link stores kind, remote id (Botbooru `post_id`, already present in cards as `extensions.botbooru.post_id`; Chub `fullPath`), URL and the last remote hash.
- **Import by URL** for any page or direct card link, with source-specific parsers where they exist (Botbooru, Chub, RisuRealm, JanitorAI where possible) and a generic "PNG/JSON/CHARX at this URL" fallback.
- **Signing in to Botbooru/Chub per user** (favorites, private cards) comes later; it needs per-user credential storage and possibly cooperation from those sites.
- **Import inbox** (replaces the Botbooru Bridge queue): a userscript or bookmarklet posts to `/api/inbox` with a per-user token. Persisted in SQLite, processed by the server without an open tab, and the userscript can ask "do I already have this?".
- **Linking an existing library**: match embedded ids first, then name + creator + text fingerprint, and let the user confirm uncertain matches in bulk.

### 11.2 Watching for updates

- Default check interval: **once a week per character**. Configurable per user and per character, but never more often than once a day.
- Default update mode: **notify only**. Nothing changes until you accept. Optional modes per character or globally: auto-accept text changes, auto-accept text and image changes. Updates are non-destructive in every mode: the old version stays in history.
- A pending update shows a field-level diff (description, personality, first message, alternate greetings, lorebook, tags, image changed yes/no).
- Requests are spread over the interval and rate-limited per site (honoring Botbooru's `x-botbooru-pace` header). Broken links are flagged, never auto-deleted.
- **Botbooru is not watched (decided 2026-12-20).** Its robots.txt (`User-agent: *`) disallows `/post/`, `/character/`, `/q/`, `/images/` and `/api/`, and a scheduled checker is an automated client even on the user's own machine. Botbooru cards are only fetched when the user acts: import by link, or "check now" on one character. The owner plans to ask the operator for an exception; until then the watcher skips Botbooru sources. Chub, RisuRealm and plain card URLs are watched as above.

### 11.3 Versions and chats

- Every accepted change is a new `card_versions` row with its parent, so history is a chain you can roll back.
- Each chat pins the card version it started with. **Default: pin**, changeable per user (and per character) to follow latest. A banner offers "this chat uses v3, v5 is available".
- Local edits are versions too, so an upstream update never silently overwrites your edits; you get a three-way choice.

### 11.4 Disk cost

Your library: 2,380 PNGs, about 5.2 GB. 63 cards over 10 MB make up 854 MB; the rest average about 1.9 MB. Most card updates change text, not art.

- The image blob is the PNG minus the card text chunks, hashed with BLAKE3. A text-only update reuses the same blob, so a new version costs a few KB of zstd-compressed JSON. Identical art used by several cards is stored once.
- **Old image versions: keep all by default.** An **archive** action (per character or library-wide, by age or size) moves old image versions into `data/archive/` as compressed packs, or to any folder or drive you choose, and leaves a small preview in the library. Archived images can be restored. Nothing is deleted unless you ask.
- Binary deltas between image versions were rejected: PNG data is already compressed, so deltas save little and make every read expensive.
- Thumbnails are generated at import, keyed by image hash; APNGs get a static first-frame thumbnail (your PR #6276 approach, not relying on `acTL` being in the first 200 bytes).

### 11.5 Card review

A review (LIB-17) is a text job about one character, with the editor's unsaved changes read but not saved. The model answers with findings; a suggestion is a quote from one field and its replacement, never a whole rewritten field, so accepting one cannot change text the user was not shown. The server places the quote itself and refuses when it is gone or appears twice. Accepting saves a new version with the reason `review`. What was accepted or dismissed is kept on the job, so every device shows the same review.

## 12. Performance targets

These go in CI as benchmarks. Following TauriTavern's method, CI counts work (allocations, instructions, layouts, bytes over the wire and to disk) on heavy fixtures, since timings on CI machines are noisy.

**No slow creep.** A rule like "fail on more than 10% versus the previous commit" lets ten PRs each add 9% and nobody is ever stopped. So:

- **Compare against a committed baseline, not the previous commit.** `perf/baseline.json` holds the expected count for every metric of every benchmark. Every PR is measured against that same file, so small increases add up against it and get caught.
- **Tight thresholds for counts.** Deterministic counts (allocations, instruction counts, bytes, layouts) fail on more than 2% over baseline (with a small absolute floor for tiny numbers). Wall-clock timings are reported but never gate a PR.
- **Fixed budgets that never move by themselves.** Each benchmark also has an absolute budget taken from the targets above (for example "character list index for 2,400 cards under N KB"). CI fails if a benchmark goes over its budget, whatever the baseline says.
- **The baseline is a ratchet.** When a PR improves a metric by more than 2%, CI asks for the baseline to be lowered in the same PR, so the gain is locked in. Raising the baseline is only possible by editing `perf/baseline.json` in a PR labeled `perf-baseline-increase`, with the reason in the description and the owner's review.
- **Drift is visible.** Every baseline increase is logged in `perf/CHANGELOG.md`, and results from each `main` commit are kept as a trend chart, with total drift since the last release shown in release notes.

- Character list of 2,400 cards: first useful paint under 1 s on a phone over LAN. The list endpoint returns a compact index (id, name, mapped tags, thumbnail hash, favorite, last chat date); the UI virtualizes the list.
- A reload with nothing changed transfers zero image bytes. Image URLs contain the content hash and are served `Cache-Control: public, max-age=31536000, immutable`; a changed avatar gets a new URL (also fixes the Firefox stale-image bug from PR #6277).
- No endpoint sends a full-size original where a thumbnail is shown.
- Settings saves send only changed keys.
- Generation tokens reach disk within 250 ms.
- Opening a chat with 5,000 messages loads only the last page; older messages page in on scroll.
- Extension message renderers only work on messages in view: scrolling a 2,000 message chat keeps at most 60 mounted, never mounts rows that only fly by, and moves what the user reads by at most 2 px (`e2e/tests/message-renderer.spec.ts`).
- Server idle memory under 100 MB with the full library indexed. Desktop window with 10 chat tabs open: under 300 MB for the whole app (to be measured against Firefox with 10 ST tabs as the baseline).

## 13. Frontend and connections

**Decided: Svelte 5 + TypeScript + Vite**, built to static files embedded in the binary, installable as a PWA on phones.

- Mobile-first layout: one column with bottom navigation on phones, split panes and tabs on desktop.
- The API client is generated from the server's OpenAPI spec (utoipa).
- Theming with CSS variables; import of ST theme colors where they map cleanly.

**Connections without the API-type split.** ST makes you first pick an API type (Text Completion, Chat Completion, NovelAI, AI Horde, KoboldAI Classic) and then a backend inside it. RustyTavern has one **Connections** list:

- Add a connection by picking the backend you run (KoboldCpp, Ollama, llama.cpp, OpenAI, Anthropic, OpenRouter, ...) or pasting a URL. The server probes it and fills in what it supports: chat and/or text completion, model name, context size, tokenizer, tool calling, vision.
- Prompt format (chat messages vs. an instruct template) is chosen automatically from what the backend supports and what the model is, with a single override.
- Samplers shown are only the ones that backend accepts.
- Connection profiles can be assigned per character, group or chat (character locks), and per background task.

**Connections and profiles (decided 2026-12-31, #1196).** A connection is the API: address, kind and key. A profile is a connection, a model, a preset and any reply settings of its own, and is what a chat picks. The storage has this split already (`api_servers` and `connections`, section 4). The Connections page shows each server once with its profiles below it, and each profile has a page of its own. A profile's own value wins over the preset the profile picks; a preset picked for the chat, character or group, or for all chats, wins over the profile. A profile can turn a tool off, never on: that is read before each round, so it also counts for a reply that is being written. The key, the address and the API style are for the server, so changing one of them on one entry changes it for all entries of that server. Two servers that become the same are joined. After such a change every entry is checked with its own model. One whose check fails is marked and asks for "Check again"; after a new address it also forgets the context size, vision and tool support it had, and until a check works its prompts are held to the smaller of its old context size and 4,096 tokens (unconfirmed). A check of a profile whose model the server does not list any more works too (#1235): it stores the new list, keeps the name of the model, marks the profile (`caps.missing`) and holds its prompts the same way until a listed model is picked. An OpenAI-compatible server that says in its model list what it is, is called that; for any other the user picks the service on its card.

- When a profile and the preset it picks both set a value, the profile wins. A preset picked closer to the chat still wins over the profile.
- A profile can turn a tool off, never on.
- The password of KoboldCpp's admin calls is stored like a key, in `api_server_passwords`, and is sent with those calls only. It stays with the address: a server that moves loses it and its picked files.

First backends: **KoboldCpp and Ollama**, then OpenAI-compatible, Anthropic, Gemini, OpenRouter, llama.cpp server. Mistral, DeepSeek, xAI, Groq, vLLM and TabbyAPI go through the OpenAI-compatible clients with a rule set each (`rt-gen/src/service.rs`: accepted settings, where the thinking is); NovelAI and the AI Horde have their own clients. The Horde cannot stream, so its client polls and cancels the job there when the reply is stopped.

### 13.1 Split view, and where Settings pages open (decided 2026-12-21, Settings changed 2026-12-25)

Before this, every button on the Settings page (Connections, Presets, World Info, Regex and the rest) opened its own tab; in browser-tab mode, a new browser tab per settings page.

| Option | For | Against |
|---|---|---|
| A. Tab per page (old behavior) | Already built; several settings pages open at once | Tab bar fills with settings; in browser-tab mode each click opens a browser tab |
| B. Split pane inside one Settings tab | One tab for all settings | Only fixes Settings; no way to keep a chat and a page side by side |
| C. General split view (chosen) | Edit World Info, a persona or a preset next to the chat it affects; Settings opens beside the chat instead of on top of it | Bigger change to the tab model and layout |

**Decided: C, built now.**

- **Two panes on wide screens** (about 1100 px and up). Each pane shows one tab; the tab bar is shared and marks which tab is in the side pane. "Open beside" in a tab's menu, or dragging a tab to the right edge, docks it. The divider drags to resize; its width is a per-device setting saved per key (section 6.4).
- **Tab model.** `TabSet` (`crates/rt-client/src/tabs.rs`, mirrored in `web/src/lib/tabs.ts`) gains the side pane's tab index and which pane has focus. Both panes are views (core rule 9): hiding, swapping or closing a pane never unloads state or loses input. Split state is saved with the tab set, per device.
- **Settings pages open inside Settings (decided 2026-12-25, #761; it replaces opening them beside the current tab).** Settings is one tab: an index of pages in groups, a box that finds a setting, and the open page next to the index. Links from the rest of the app open the page there too. Ctrl+click or middle-click opens a page in a tab of its own instead, and tabs of single pages saved by older versions still open.
    - The pages, their groups and what the box finds come from one list, `web/src/lib/settings/pages.ts`. A setting is found on its page by `data-setting`. `pages.test.ts` lists every setting, so one cannot disappear unnoticed.
    - Settings opens on **In use now** (#892): the connection, preset and persona for all chats, changed in place. On a phone it is above the index. On a computer it is the Overview page, with **Changed by you** under it: each setting whose stored value differs from its default, its value in words and a Reset.
    - `stored` on a setting in `pages.ts` says how to read its stored value and how to clear it. `pages.test.ts` names every setting without one and the reason, such as a permission or a change that cannot be undone. Reset deletes the key with its base revision, and Undo saves the old value the same way, so neither replaces a newer change from another tab.
    - The layout follows the width of the pane, not the window. Under 640 px, on a phone or beside a chat, the index comes first and back returns to it.
    - A page is loaded again each time it opens, unless it holds typed text or unsaved changes: then it stays alive behind the others. Closing Settings asks about unsaved changes on every page.
    - Where Settings was left is kept per device, like the tabs.
- **Keyboard.** Tab shortcuts (close, next, previous) act on the focused pane.
- **Phones and narrow windows** show one pane. A docked tab becomes a normal tab again. Settings opened from a link in another view, and an extension's panel, open over that view, and the back button or back gesture returns to it (UI-08).
- **Browser-tab mode** gets the same split view inside each browser tab, so opening Settings from a chat does not open a browser tab.

## 14. Deployment

**Single binary with a desktop app.** Running `rustytavern`:

- starts the server, and
- opens a **native desktop window**, not a browser. One window with in-app tabs (section 6.3), far lighter than one browser tab per chat.

**Which engine draws the window (decided: two backends, a benchmark picks the default).** The Svelte UI compiles to plain HTML, CSS and JavaScript, so any web engine can display it; the choice is which engine:

| Option | Engine on Windows | Memory | Readiness | Same Svelte UI |
|---|---|---|---|---|
| System webview (`wry`) | WebView2 (Chromium) | Chromium-level: its own browser, renderer and GPU processes, close to Electron on Windows | Mature | Yes |
| Embedded **Servo** (Rust engine, on crates.io since April 2026, monthly releases) | Servo (not Chromium) | Not measured yet; one process, no separate browser runtime | Usable but young: the embedding API still has breaking changes, and some web features may be missing | Yes, if Servo renders it correctly |
| Native Rust GUI (Slint, iced) | None | Lowest | Mature | No: a second UI to build and maintain, and UI extensions could not use the SDK |
| User's own browser in app mode | Whatever they use | Same as that browser | Mature | Yes |

The desktop shell sits behind a small `rt-desktop` interface with two backends: **Servo (default on every platform, decided by the owner for one consistent engine everywhere)** and the system webview (WebView2, WKWebView, WebKitGTK) as a fallback the user can pick in settings or with `--webview=system`.

**Servo runs as its own program** (`rustytavern-servo`, crate `rt-servo-host`, shipped in the `lib` folder next to `rustytavern`). Servo links its own older SQLite, and Cargo allows only one SQLite per program, so it cannot live in the server binary. `rt-desktop` owns the tray and the system webview (on Linux a separate program too, `rustytavern-webview`, so that `rustytavern` starts without WebKitGTK), starts the Servo program, talks to it over stdin/stdout and falls back to the system webview if it fails to start or crashes early. A Servo crash never takes the server down, and Servo upgrades never have to agree with the server's dependency versions. Details: `docs/desktop.md`.

First benchmark (`spikes/desktop-engine/RESULTS.md`, Windows, 10 chats): WebView2 227 MB, Servo 299 MB, Firefox with 10 browser tabs about 930 MB. Both embedded engines use about a quarter of Firefox; the in-app tab design matters more than the engine. Servo drew the Svelte UI correctly and is slightly heavier than WebView2 on Windows; the owner accepted that for a uniform engine. A stress test (10 to 250 chats, 3 to 20 replies streaming, 60 runs) had no crashes or hangs on either engine; at 100 chats WebView2 used 502 MB and Servo 574 MB. Memory grows with chat data held in the page, so the client keeps only a window of each long chat in memory and loads a tab's chat the first time it is shown.

**Each platform (decided approach; only Windows measured so far).** The system webview backend uses whatever engine the OS provides, through `wry`:

| Platform | Engine | How users get it | Updates | Known issues |
|---|---|---|---|---|
| Windows 10/11 | WebView2 (Chromium) | Preinstalled on Windows 11; the installer adds the runtime on Windows 10 | Evergreen, updates itself | Several processes; measured here (section above) |
| macOS | WKWebView (Safari's WebKit) | Part of macOS | Only with OS updates, so old macOS keeps an old WebKit | Some newer web features arrive later than in Chromium; not measured yet |
| Linux | WebKitGTK | Distro package, a dependency of the app package | Depends on the distro, versions vary widely | Blank windows or glitches on some GPU and driver setups (often NVIDIA or Wayland); workarounds are environment variables such as `WEBKIT_DISABLE_DMABUF_RENDERER=1` at the cost of slower rendering; not measured yet |
| Android (later, if a wrapped app is wanted) | System WebView (Chromium) | Part of Android | Through Play Store | Phones use the PWA in the browser first |

What this means for RustyTavern:

- **The UI targets the oldest engine we support**, which is WebKit on macOS and Linux. The Vite build sets a fixed Safari and WebKitGTK baseline, and UI code avoids features that baseline lacks (or ships a fallback). Chrome-only features are not used.
- **Servo is the default**: the same engine and version on every desktop platform, shipped inside the binary, so the UI only has to target one desktop engine plus the browsers people use. The system webview is the fallback if Servo misbehaves on a machine. Servo lists Windows, macOS, Linux and Android as supported (unverified here beyond Windows).
- **The browser is always the fallback**: if the desktop window misbehaves on a system, `--headless` plus any browser gives the same UI.
- **Testing**: CI builds the desktop shell on Windows, macOS and Linux runners. UI tests run in Playwright against its Chromium, WebKit and Firefox engines, which covers the engines behind every webview. A smoke test drives the real desktop window through WebDriver where the platform has one (WebView2 and WebKitGTK; macOS WKWebView has no WebDriver, so it gets a manual checklist each release). The memory benchmark is rerun on macOS and Linux before the M1 release.

**Servo as default: risks and how they are handled.**

| Risk | Handling |
|---|---|
| Young engine, embedding API changes every month | Pin an exact Servo version in `Cargo.lock`; all Servo calls live in one `rt-desktop` module; upgrade on a schedule (at most once per RustyTavern minor release) after the UI test suite and memory benchmark pass on the new version |
| Missing or buggy web features | UI tests run on Servo in CI; any feature Servo lacks gets a fallback or is avoided; extension UI uses the declarative kit (section 10.2), which only needs basic HTML and CSS |
| Draws at 30 frames per second in some cases (stress test) | Investigate as a Servo setting or report upstream; acceptable for chat, tracked |
| Heavier than WebView2 on Windows (about 15% at 100 chats) | Accepted; client keeps only a window of each long chat in memory |
| Bigger binary (Servo host was 117 MB) and longer builds | Release builds only; dev builds can use the system webview |
| A machine where Servo fails to start or draw | Automatic fallback to the system webview with a notice, plus the setting |

**Reconsider the default if** Servo stops publishing releases for six months, a Servo upgrade breaks the UI and cannot be fixed within one release cycle, Servo uses more than 25% more memory than the system webview in the benchmark, or users report crashes or rendering bugs that the fallback has to cover on more than one platform.

**Browser access is unchanged.** The server serves the same web UI to any browser, including phones; the desktop window is an optional frame around it. In a browser the user picks the tab mode (section 6.3): in-app tabs, or one chat per real browser tab.

**Native UI later, not now.** Client logic (API types, op queue, events, settings scopes, view models) lives in a shared `rt-client` crate, so a native UI (Slint, or Blitz from Dioxus) could be added later without duplicating logic; only the screens would be written twice. Writing our own web engine was assessed and rejected: it is years of work for several people before any RustyTavern feature. Whatever the engine, the UI is kept lean: one renderer, virtualized chats, hidden tabs kept but parked, no heavy iframes by default.
- Tray icon: closing the window keeps the server running so your phone can still connect; quit from the tray.
- `rustytavern --headless` runs only the server (Docker, home server, Raspberry Pi).

**Other targets:**
- Phone: the same UI over LAN or Tailscale, installable as a PWA. Connect a phone by scanning a QR code shown on the desktop (OPS-12): the code holds the server address and a single-use pairing code that lasts five minutes, the phone trades it for a device token (stored hashed, like sessions), and paired devices are listed and can be unpaired. A device token ends when it is unpaired, the password changes or it goes unused for 90 days. Native mobile apps are an idea for later (OPS-11).
- The desktop window on another server (OPS-15, `docs/desktop.md`): the window can show a RustyTavern elsewhere, and then nothing is served or opened on this computer. The choice is a file under `data/desktop/`, since the database stays closed. The page that asks for the address is a small loopback server of its own with a token, and each server gets its own browser profile, because the other server's pages are not trusted.
- Another server: chosen characters and chats can be copied to a second RustyTavern, such as one on a phone (OPS-14, `docs/copy.md`). The receiver downloads them with a code, or reads a file. Copied records share a uid and remember the revision they were copied at, so changes can be pushed back later.
- Docker image (static musl build, Chainguard static base), `data/` as a volume.
- **Security**: `Referrer-Policy: no-referrer`; user-entered endpoints (custom URLs, proxies, MCP) need per-origin approval, and an admin can restrict which hosts users may reach.
- **Multi-user with passwords** from the start: argon2 password hashes, session cookies, CSRF protection, per-user data. Auth is required when listening beyond localhost. HTTPS via a supplied certificate (`--tls-cert`, `--tls-key`) or behind Caddy, nginx or Tailscale Serve; forwarded headers count only with `--trust-proxy`, which also requires passwords on localhost (`docs/https.md`).
- **ST interop**: `rustytavern import-st <path>` reads characters, chats, group chats, World Info, personas, presets, tags and `tag_map`, Tag Merger rules, MemoryBooks books and extension settings. Read-only on the ST folder, re-runnable, reports what it skipped. `export-st` writes the same data back out, and the JSONL destination (4.2) can keep chats live in an ST folder.
- Release builds via GitHub Actions (cargo-dist) for Windows, macOS and Linux (x64/arm64).

## 15. License (decided)

No code is ported from ST or MemoryBooks anymore, so every option is now possible.

| License | Others can make closed forks | Hosted forks must share source | Can later reuse ST/AGPL code | Adoption by companies |
|---|---|---|---|---|
| **AGPL-3.0-or-later** | No | Yes | Yes | Low |
| GPL-3.0-or-later | No | No (hosting is not distribution) | Only as an AGPL-licensed combination | Low to medium |
| MPL-2.0 | Partly (file-level copyleft) | No | No | Medium |
| MIT / Apache-2.0 | Yes | No | No | High |

**Decided (2026-12-19): AGPL-3.0-or-later** for the app (`LICENSE`), **MIT OR Apache-2.0** for the extension SDK and WIT interfaces (`sdk/`).

- You do not plan to sell it. The main risk to a donation-funded project is someone taking it, hosting it as a paid service and keeping their changes closed. AGPL is the only license here that blocks that.
- It matches the ecosystem: ST, TauriTavern, Agnai, Otaku, LettuceAI and MemoryBooks are all AGPL, so contributors already know it, and if you ever want to reuse ST presets or code it stays possible.
- A permissive SDK lets extension authors choose their own license.
- The cost: companies avoid AGPL. That does not matter for your goals.

## 16. Repository and tracking

**One repository**, `github.com/RustyTavern/RustyTavern`: a Cargo workspace plus the web app, so API and UI change in one pull request and one CI run.

```
crates/
  rt-server/     binary: axum HTTP, auth, static files, desktop window, tray, CLI (import-st, export-st, backup)
  rt-core/       domain types: cards (V1/V2/V3, CHARX), chats, groups, messages, World Info, macros
  rt-store/      SQLite schema, migrations, writer task, outbox, blob store, backups
  rt-prompt/     prompt builder, presets, instruct templates, tokenizers, World Info activation
  rt-gen/        model backends, capability probing, streaming
  rt-engine/     generation queue, running a job, gathering prompt parts
  rt-embed/      built-in embedding model, vector cache
  rt-android/    the server as a library inside the Android app
  rt-http/       the HTTP client builder every outgoing request starts from
  rt-library/    sources, watchers, inbox, drop folder, versions, archive, thumbnails
  rt-ext/        extension storage, WASM extension host, capability checks, MCP client
  rt-interop/    SillyTavern import/export, JSONL destination, st-compat layer
web/             Svelte app (PWA)
android/         the Android app around rt-android
sdk/             @rustytavern/sdk (TS types), wit/ interfaces
extensions/      extensions that come with the program
docs/
```

**Decided (2026-12-22):** the interfaces between these crates, the shape of a job and who owns which files are in `docs/core-interfaces.md`.

Separate repositories later, when they need their own releases: the extension catalog, the docs site, the userscript.

**Tracking:** a GitHub Project on the RustyTavern org, with one issue per feature from `FEATURES.md`, milestones per release, and labels for area and priority.

## 17. Build order and milestones

| Milestone | Contents |
|---|---|
| **M0 Foundation** | Workspace, CI, SQLite store and migrations, card parsing (PNG/APNG/CHARX, V1-V3), blob store, ST importer for characters and chats, auth and users |
| **M1 First usable version** | Solo and group chats (incl. convert solo to group), swipes, branches, op-based sync, server-owned generation with queue, crash recovery, KoboldCpp and Ollama connections, prompt builder with presets and World Info, desktop window with tabs, mobile web UI, character list with thumbnails, ST export |
| **M2 Library and tags** | Sources (Botbooru, Chub), import by URL, inbox, drop folder, watching, versions, archive, tag vocabulary with built-in embedder, duplicate finder |
| **M3 Memory** | Memory books, auto memories, catch-up, topical clips, tiers, trackers |
| **M4 Extensions and tools** | UI SDK, WASM host, MCP and tools, extension catalog, st-compat layer |
| **Later** | Items marked P2/P3 in `FEATURES.md` |

## 18. Decisions so far

From the owner's answers on 2026-12-19:

- Cards stay PNG at the edges; a drop folder keeps copy-paste working.
- SQLite is the source of truth; JSONL as a second, log-fed destination, off by default.
- No MemoryBooks port; its features inspire the memory module, and Aiko Hanasaki is credited. Not contacting the author for now; revisit at the memory milestone.
- Popular extensions' features become built-in candidates; new extension model first, then a versioned ST interop layer.
- Svelte 5 for the frontend.
- Multi-user with passwords from the start.
- Group chats in the first usable version, including converting a solo chat to a group with its history.
- Chats pin card versions by default; user setting to follow latest.
- Old character images: keep all by default, with an archive option.
- Source checks weekly by default, never more than daily; notify-only by default, auto-update (with or without images) opt-in.
- Built-in embedding model by default.
- KoboldCpp and Ollama first; no API-type split in the connection UI.
- Public Botbooru/Chub APIs and import by URL first; per-user site logins later.
- Single binary with a native desktop window; tabs never unload; low memory is a goal. Owner prefers no Chromium-based engine (open question 1).
- Old image archive goes to `data/archive/` by default.
- JSONL files are for users, not the system: RustyTavern only writes them (when enabled) and reads them back only through an explicit re-import.
- Notifications are in-app for now; web push later.
- Settings must never be overwritten by another tab (section 6.4).
- Desktop window: Servo is the default engine on every platform; the system webview is a selectable fallback (risks and review criteria in section 14).
- Client logic in a shared `rt-client` crate so a native UI stays possible; no native UI and no own web engine for now.
- Embedder: built-in base model plus a personal adapter trained from merge decisions; LoRA fine-tuning later and optional.
- Live Markdown, Random Character and Chat Cleaner become core features.
- Repo confirmed: `github.com/RustyTavern/RustyTavern`.
- License: AGPL-3.0-or-later for the app, MIT OR Apache-2.0 for the SDK.
- Botbooru update watching is on hold out of respect for its robots.txt; only user-initiated fetches (import by link, check now). The owner will ask the operator for an exception (section 11.2).

From the owner's answers on 2026-12-21:

- General split view on wide screens (section 13.1). Settings pages opened beside the current tab until 2026-12-25, when the owner chose to open them inside Settings, next to its index.
- SillyTavern support is a bundled module behind one `Interop` interface, on by default and switchable off; it moves to a WASM extension at M4 only if the API carries it within the perf budgets (section 10.3).
- Card creator (EXT-15) is a first-party extension: a best-in-class interactive flow plus an optional head-to-head mode where two drafts compete each round (built in 0.4, `docs/card-creator.md`).
- Release 0.3 includes all M4 extension work and the card creator, and no memory books. Extension trust, installation, SDK stability, catalog and tested ST extensions: section 10.4.

From the owner's answers on 2026-12-22 and 2026-12-23:

- Built-in local model: llama.cpp's own server runs as a downloaded sidecar process, started with `--cache-reuse`. No embedded engine and none of our own (`docs/spikes/local-model-engine.md`, `docs/spikes/own-rust-engine.md`). Not in 0.3.

## 19. Open questions

None right now.
