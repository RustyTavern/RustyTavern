# Extensions

Extensions add panels, message buttons, things under messages and slash commands to RustyTavern (EXT-01), and can do work on the server, such as adding to prompts (EXT-02). This page is for the people who use them and the people who write them. How the isolation works is in [extension-sandbox.md](extension-sandbox.md).

## Using extensions

**Install (admin).** Settings, Extensions. Before anything is installed you see what it can do, and whether it contacts other servers, costs money or changes chats. There are three ways:

- **Browse the catalog…** lists extensions that were reviewed. What you download has to match the reviewed files exactly, or it is not installed.
- **Address of an extension** takes the address of a `manifest.json`, or a folder or repository on GitHub. Nobody reviewed these, so look at who made it. An address on your own network has to be allowed first.
- **Install from a folder…** takes the extension's folder, or its files where the browser cannot pick a folder.

Installing a newer version over an old one keeps what it stored.

**Slow connections.** A large file gets more time, about five minutes for the largest server part (16 MB), which works from about 0.5 Mbit/s. A download stops with an error when the site sends nothing for a minute, and nothing is installed. Press "Install" again to retry.

**Updates only notify.** Once a week, and when you press "Check for updates", the server asks where each downloaded extension came from whether there is a newer version. The same version with other files, other permissions or another schedule counts too. Settings then says how many are waiting, and nothing changes until an admin presses "Update". A version that asks for more access is off for each user until they agree to it. Extensions installed from files are never checked, and without downloaded extensions the server contacts nobody.

**What changed.** The dialog of an update shows the notes of the versions after yours, when the extension has them ([how](#saying-what-changed)).

**Comes with RustyTavern.** Settings, Extensions also lists the extensions that are part of the program. Installing one downloads nothing. A new RustyTavern version can bring a newer one, and an admin updates it the same way.

**Turn on (each user).** An installed extension runs for nobody until they turn it on. The switch shows what it asks for, and nothing runs before you agree. An update that needs more stays off for you until you agree again.

**From SillyTavern.** Three SillyTavern extensions can run too: [st-extensions.md](st-extensions.md).

**Card creator.** It comes with RustyTavern and writes a character card with you: [card-creator.md](card-creator.md).

**Two kinds:**

| Kind | Can reach | Who turns it on |
|---|---|---|
| Sandboxed (normal) | What you agreed to. No sign-in, nothing else of the app, and no network except websites it names | You |
| Full access | Everything you can do, and other websites | An admin allows it on the server, then you |

**When something goes wrong:**

- An extension that fails, hangs or sends nonsense is stopped, and Settings, Extensions says why. "Start again" tries once more.
- A part on the server that hangs, crashes or takes too much memory is stopped, and the reply goes on without it. Settings, Extensions shows the last problem. After three such failures in a row it is paused for you until you press "Start again" or it is updated.
- A full access extension is part of the page, so turning it off takes full effect after a reload.
- `?extensions=off` in the address opens the app in that tab without any extension, for one that hides Settings.
- [Safe mode](safe-mode.md) turns all of them off for everyone, and the server refuses their calls too.

**Uninstall (admin).** Removes it for everyone. What it stored goes to each user's trash for 30 days.

## Writing one

An extension is a folder with `manifest.json` and one ES module, a part for the server (below), or both. `sdk/ui/examples/word-count/` uses most of the SDK in about 140 lines; copy it to start. `sdk/ui/examples/message-marks/` draws under messages.

```json
{
  "id": "word-count",
  "name": "Word count",
  "version": "1.0.0",
  "sdk": "^0.1",
  "main": "main.js",
  "permissions": ["ui:panel", "chat:read"]
}
```

```js
export default async function activate(rt) {
  const panel = rt.ui.panel({ id: 'stats', title: 'Word count' });
  const { messages } = await rt.chat.history();
  await panel.render([{ type: 'text', text: `${messages.length} messages` }]);
}
```

| Field | Meaning |
|---|---|
| `id` | 1 to 64 lowercase letters, digits and `-`. Never change it: storage and grants belong to it. |
| `name`, `description`, `author` | Shown to users, as plain text. |
| `version` | Semantic version. |
| `sdk` | The SDK versions it works with. The server refuses to install one outside its own version. |
| `main` | The module, at most 2 MB. Bundle everything into it: a sandboxed extension cannot import other files. Leave it out if there is only a server part. |
| `server` | The part that runs on the server: `{"file": "server.wasm", "every_minutes": 60}`. `every_minutes` (5 to 10080) goes with `hook:schedule`. |
| `kind` | `sandboxed` (default) or `trusted` for full access. |
| `permissions` | What it needs, for a sandboxed one. Users agree to all or none. |

Permissions: `ui:panel`, `ui:message-action`, `ui:message-renderer`, `ui:slash-command`, `storage`, `chat:read`, `chat:write`, `generate`, `characters:create`, and the ones for the server part below. `rt.ui.toast` needs none.

The types in `sdk/ui/index.d.ts` describe every call. For completion in an editor, add `/** @type {import('<path>/sdk/ui').Activate} */` above the function.

### Saying what changed

A `CHANGELOG.md` next to `manifest.json` is shown before an update, as plain text. Give each version a `## ` heading, such as `## 1.1.0`, and add one whenever you raise the version:

```markdown
## 1.1.0

- Counts words per character.

## 1.0.0

- First version.
```

It can be at most 256 KB. One in the catalog is named in the entry (below), one at an address is read from next to the manifest, and one that comes with RustyTavern is built in. Without it the dialog says there are no notes.

### Rules worth knowing

- **It runs once per open tab.** Keep anything that matters in `rt.storage`, not in variables.
- **Panels are described, not drawn.** `render` takes the whole view each time; the app draws it in the user's theme. Give a control a `key` if things around it come and go. There is no HTML.
- **A write can conflict.** `rt.storage.set` rejects with the code `conflict` when another tab or device changed the value since it was read. Read it again and decide.
- **Model requests are jobs on the server.** They run behind chat replies and go on when the tab closes. Call `rt.model.list()` at the start to pick up results, and `rt.model.used(id)` when a result was dealt with. At most 4 can wait at a time.
- **Text fields:** an `input` reports its value when the user leaves it. With `live` it also does while they pause typing, so a closed tab loses nothing. `rows` sets the height of a `multiline` one (SDK 0.1.2).
- **`rt.model.estimateTokens(text)`** is a quick estimate made in the browser, not the count of the user's model (SDK 0.1.2).
- **A message has its text twice.** Draw `message.shown` (SDK 0.1.4): the names are filled in, as in the chat. Use it to count, search or ask a model too. `message.text` is the text as stored, with `{{user}}` and `{{char}}`. Start from that one for `rt.chat.edit`, or the names are written into the message for good. Other macros, such as `{{random}}`, stay as written in both.
- **Chats:** an extension works on chats that are on screen, or on the one used last while its panel covers it.
- **Limits:** 50 calls at once, then 100 per second; three toasts in five seconds; 2000 nodes in a panel. Storage limits are in [extension-storage.md](extension-storage.md). An extension that does not answer for 3 seconds is stopped, so split long work up.
- **Full access** extensions get the same `rt` and the page as well. The page's own code is not an API and changes without notice.

### Handing over a card

`rt.characters.save(card)` (SDK 0.1.2, needs `characters:create`) opens a dialog of the app with the card's text. The user picks a picture and then adds the character to the library or downloads a V3 PNG card. It resolves to `'added'`, `'updated'`, `'downloaded'` or `null`.

- It works only while a press on something of the extension is being handled; otherwise it rejects with `not_pressed`.
- A card has text fields only. A lorebook, regex scripts or other data is refused, because the dialog could not show what they do.
- `rt.characters.save(card, { key })` (SDK 0.1.3) names the card, for example with the id of your draft. The first save makes a character; the same key again offers to update that one. Fields you leave out stay as they are in it. Without a key every save makes a new character.
- It cannot read a character, and it cannot change one that it did not make itself. The dialog says when it updates one, and whether the user changed it in between.

A panel with `library: true` also gets a button in the character library.

### Drawing under messages

A message renderer (SDK 0.1.1, needs `ui:message-renderer` and `chat:read`) shows something under the text of messages:

```js
await rt.ui.messageRenderer({
  id: 'length',
  mount: (slot) => slot.render([{ type: 'badge', text: `${slot.message.shown.length} characters` }]),
});
```

A chat can be thousands of messages long, and only the rows near the screen exist. So the app tells a renderer which messages are in view:

| Call | When | What to do |
|---|---|---|
| `mount(slot)` | The message came into view | Draw it, or draw nothing |
| `update(slot)` | It was edited, hidden, shows another alternate reply, is being written, or the persona was renamed or switched | Draw it again. Left out: `mount` is called again |
| `unmount(slot)` | It left view | Stop timers, forget the slot |

What the app promises:

- For one slot the order is `mount`, any number of `update`, one `unmount`. A message that comes back gets a new slot.
- `slot.message` is always the newest version. Changes are gathered: at most about ten calls per second, and three for a reply being written.
- A message that only flies by in a fast scroll is not mounted, however slow the device.
- `slot.render` may be called at any time while mounted, for example when stored data changed. Afterwards it does nothing.
- The user's place in the chat stays when views appear or change height. A message that comes back shows its last view, with its controls off, until it is drawn again.
- One message that fails, or a view that is refused, does not affect the others.

What a renderer must do:

- **Be able to draw any message from `slot.message` and stored data alone.** The app may unmount and mount at any moment: a scroll, a hidden tab, a reload, another device. Keep nothing else in a slot.
- **Read stored data once, not per message**, and draw the slots in view again from `rt.storage.onChange`.
- Stay within 200 nodes per message. An extension can add 4 renderers.

### The server part

A server part is a WASM component against [`sdk/server/wit/extension.wit`](../sdk/server/wit/extension.wit), at most 16 MB. Any language with component support works; `sdk/server/examples/story-clock/` is a sample in Rust with a panel. `scripts/build-guests` builds it.

It exports one function, `handle(event, input)`. Input and answer are JSON text. Ignore fields you do not know.

| Event | Permission | Input | Answer | Time |
|---|---|---|---|---|
| `before-prompt` | `hook:before-prompt` | `chat_id`, `character_id`, `kind`, `preview` | `{"add": [{"text": "...", "depth": 2}]}` or `null` | 3 s |
| `after-reply` | `hook:after-reply` | `chat_id`, `message_id`, `kind` | Not used | 60 s |
| `import` | `hook:import` | `character_id` | Not used | 60 s |
| `schedule` | `hook:schedule` | Nothing | Not used | 60 s |
| `route` | (none) | `name`, `input`, `chat_id` | Any JSON, up to 1 MB | 30 s |

- **`before-prompt`** adds text to replies, `depth` messages from the end of the history: at most 10 texts and 32 KB together. The prompt inspector shows it under the extension's name. It is also called when the inspector shows a prompt (`preview`), so change nothing then. A reply that could not start, for example because the disk was full, is tried again and calls it each time, so do not count replies with it. Summaries and model requests of extensions do not call it.
- **`after-reply`**, **`import`** and **`schedule`** wait in the database and run behind the chat, one at a time per extension and user, in order. Each runs at most once: one that the server's end cut off is reported and not repeated. After a pause a schedule runs once, not once for every time it missed. The folder import from SillyTavern does not call `import`.
- **`route`** answers `rt.server.call(name, input)` from the extension's own module. A request sent again gets the first answer. To refuse, return an error; its message reaches the caller.

What it can call:

| Function | Permission |
|---|---|
| `log` | (none), 100 lines per call |
| `values`, `set-value` | `storage`, shared with `rt.storage` |
| `history` | `chat:read`, the chat the event is about |
| `edit-message` | `chat:write`, the same chat; refused in `before-prompt` |
| `character` | `characters:read` |
| `fetch` | `net:<host>`, such as `net:api.example.com` or `net:192.168.1.5:8080` |

- **Private messages in a group.** `history` has the words of every message and does not say which members heard it. Text that `before-prompt` makes from them goes to whoever writes the reply, also a member who did not hear them.
- **Every call starts fresh.** Nothing stays in memory; keep it in the storage.
- **Limits:** 64 MB of memory; requests and answers of `fetch` up to 4 MB each; at most 20 hosts.
- **`fetch`** goes to the exact host over HTTPS and does not follow redirects. Addresses on the server itself or its local network, and plain HTTP, also need an admin's approval, as for connections.
- **There are no files, environment variables or sockets.** The clock and random numbers work.

The SDK is 0.x: a minor version may break extensions until 1.0.

### Getting into the catalog

The catalog is [`catalog/extensions.json`](../catalog/extensions.json) in this repository. Open a pull request that adds an entry, or changes yours for a new version:

```json
{
  "manifest": { "id": "word-count", "name": "Word count", "version": "1.0.0", "sdk": "^0.1", "main": "main.js", "permissions": ["ui:panel"] },
  "module": "https://raw.githubusercontent.com/you/word-count/v1.0.0/main.js",
  "sha256": "ece52f0e…",
  "page": "https://github.com/you/word-count"
}
```

| Field | Meaning |
|---|---|
| `manifest` | Your whole `manifest.json`. |
| `module` | An `https` address of the module that never changes, so a tag or commit and not a branch. It has to answer with the file itself, not a redirect. |
| `sha256` | From `sha256sum main.js`. |
| `server`, `server_sha256` | The same two for the WASM file, when the manifest names a [server part](#the-server-part). Leave out `module` and `sha256` if there is only a server part. |
| `changelog`, `changelog_sha256` | Optional: the same two for [`CHANGELOG.md`](#saying-what-changed). Without a matching hash it is not shown. |
| `page` | Optional: where people can read about it. |

A reviewer reads the module, and the source of a server part, and checks that it does what its description says and asks for no more than it needs. `cargo test -p rt-ext catalog` checks the file. Whether an extension contacts servers, costs money or changes chats is worked out from its permissions, so it is not a field.

A server reads the catalog from the `main` branch. `RT_EXTENSION_CATALOG` names another index file by its address, or turns the catalog off with `off`.

Both files have to match their hash, or nothing is installed. Servers before 0.5 list an extension with a server part as one they cannot install. For reviewers: a 0.4 server shows an entry with only a server part with the reason `missing field module`, and does not say that it can still be installed from its folder. That is expected, not a mistake in the entry.

An address that people install from needs only `manifest.json` with the files it names next to it, on the same site.

After a change to the Word count or Story clock sample, raise its version in the manifest and update its entry. The test above fails until the hashes match.

## For developers of RustyTavern

| Part | Where |
|---|---|
| Manifest check | `crates/rt-ext/src/manifest.rs` |
| Installed extensions and grants | `crates/rt-store/src/extensions.rs`; `require` is the one check |
| Install, enable and frame routes | `crates/rt-server/src/ext_install.rs` |
| Catalog index, hashes, versions | `crates/rt-ext/src/catalog.rs` |
| Catalog, install by address and update check | `crates/rt-server/src/ext_catalog.rs`, `crates/rt-store/src/extension_sources.rs` |
| Chat and model calls of extensions | `crates/rt-server/src/ext_calls.rs` |
| Extensions that come with RustyTavern | `extensions/`, listed in `INCLUDED` in `catalog.rs`. Raise the version in the manifest with every change, or servers do not see the update |
| Cards from extensions | `crates/rt-server/src/ext_cards.rs`, `web/src/components/ext/SaveCard.svelte` |
| SDK types and runtime | `sdk/ui/index.d.ts`, `sdk/ui/runtime.js` |
| Server parts: running them, and what they can call | `crates/rt-ext/src/wasm/` |
| Their hooks, failures and pauses | `crates/rt-store/src/server_extensions.rs` |
| Their routes, prompt text and background work | `crates/rt-server/src/ext_server.rs` |
| Host in the web client | `web/src/lib/ext/` (`methods.ts` lists every call) |
| Message renderers | `web/src/lib/ext/rows.svelte.ts` (what is in view), `web/src/components/ext/MessageView.svelte` |
| Tests | `e2e/tests/extensions.spec.ts`, `extensions-sandbox.spec.ts`, `extension-catalog.spec.ts`, `extensions-server.spec.ts`, `message-renderer.spec.ts` (2,000 messages), `card-creator.spec.ts`; `crates/rt-ext/tests/wasm.rs` |

To add a permission: `manifest.rs`, its text in `permissions.ts`, and `effects.ts`, which says whether it contacts servers, costs money or changes chats.

To add a call: a method in `methods.ts` with its permission and parameters, a route that calls `require` in the same transaction as its work, the runtime and the types, and a line in the hostile test.

To add a call for server parts: a function in `extension.wit`, its check and work in `wasm/host.rs`, a case in the test guest (`crates/rt-ext/tests/guest`) that tries it without the grant, then `scripts/build-guests`. New fields in the JSON need no change to the interface.
