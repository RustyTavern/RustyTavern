# Extensions

Extensions add panels, message buttons, things under messages and slash commands to RustyTavern (EXT-01). This page is for the people who use them and the people who write them. How the isolation works is in [extension-sandbox.md](extension-sandbox.md).

## Using extensions

**Install (admin).** Settings, Extensions. Before anything is installed you see what it can do, and whether it contacts other servers, costs money or changes chats. There are three ways:

- **Browse the catalog…** lists extensions that were reviewed. What you download has to match the reviewed file exactly, or it is not installed.
- **Address of an extension** takes the address of a `manifest.json`, or a folder or repository on GitHub. Nobody reviewed these, so look at who made it. An address on your own network has to be allowed first.
- **Install from a folder…** takes the extension's folder, or its files where the browser cannot pick a folder.

Installing a newer version over an old one keeps what it stored.

**Updates only notify.** Once a week, and when you press "Check for updates", the server asks where each downloaded extension came from whether there is a newer version. Settings then says how many are waiting, and nothing changes until an admin presses "Update". A version that asks for more access is off for each user until they agree to it. Extensions installed from files are never checked, and without downloaded extensions the server contacts nobody.

**Turn on (each user).** An installed extension runs for nobody until they turn it on. The switch shows what it asks for, and nothing runs before you agree. An update that needs more stays off for you until you agree again.

**From SillyTavern.** Three SillyTavern extensions can run too: [st-extensions.md](st-extensions.md).

**Two kinds:**

| Kind | Can reach | Who turns it on |
|---|---|---|
| Sandboxed (normal) | What you agreed to: no network, no sign-in, nothing else of the app | You |
| Full access | Everything you can do, and other websites | An admin allows it on the server, then you |

**When something goes wrong:**

- An extension that fails, hangs or sends nonsense is stopped, and Settings, Extensions says why. "Start again" tries once more.
- A full access extension is part of the page, so turning it off takes full effect after a reload.
- `?extensions=off` in the address opens the app in that tab without any extension, for one that hides Settings.
- [Safe mode](safe-mode.md) turns all of them off for everyone, and the server refuses their calls too.

**Uninstall (admin).** Removes it for everyone. What it stored goes to each user's trash for 30 days.

## Writing one

An extension is a folder with `manifest.json` and one ES module. `sdk/ui/examples/word-count/` uses most of the SDK in about 140 lines; copy it to start. `sdk/ui/examples/message-marks/` draws under messages.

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
| `main` | The module, at most 2 MB. Bundle everything into it: a sandboxed extension cannot import other files. |
| `kind` | `sandboxed` (default) or `trusted` for full access. |
| `permissions` | What it needs, for a sandboxed one. Users agree to all or none. |

Permissions: `ui:panel`, `ui:message-action`, `ui:message-renderer`, `ui:slash-command`, `storage`, `chat:read`, `chat:write`, `generate`. `rt.ui.toast` needs none.

The types in `sdk/ui/index.d.ts` describe every call. For completion in an editor, add `/** @type {import('<path>/sdk/ui').Activate} */` above the function.

### Rules worth knowing

- **It runs once per open tab.** Keep anything that matters in `rt.storage`, not in variables.
- **Panels are described, not drawn.** `render` takes the whole view each time; the app draws it in the user's theme. Give a control a `key` if things around it come and go. There is no HTML.
- **A write can conflict.** `rt.storage.set` rejects with the code `conflict` when another tab or device changed the value since it was read. Read it again and decide.
- **Model requests are jobs on the server.** They run behind chat replies and go on when the tab closes. Call `rt.model.list()` at the start to pick up results, and `rt.model.used(id)` when a result was dealt with. At most 4 can wait at a time.
- **Chats:** an extension works on chats that are on screen, or on the one used last while its panel covers it.
- **Limits:** 50 calls at once, then 100 per second; three toasts in five seconds; 2000 nodes in a panel. Storage limits are in [extension-storage.md](extension-storage.md). An extension that does not answer for 3 seconds is stopped, so split long work up.
- **Full access** extensions get the same `rt` and the page as well. The page's own code is not an API and changes without notice.

### Drawing under messages

A message renderer (SDK 0.1.1, needs `ui:message-renderer` and `chat:read`) shows something under the text of messages:

```js
await rt.ui.messageRenderer({
  id: 'length',
  mount: (slot) => slot.render([{ type: 'badge', text: `${slot.message.text.length} characters` }]),
});
```

A chat can be thousands of messages long, and only the rows near the screen exist. So the app tells a renderer which messages are in view:

| Call | When | What to do |
|---|---|---|
| `mount(slot)` | The message came into view | Draw it, or draw nothing |
| `update(slot)` | It was edited, hidden, shows another alternate reply, or is being written | Draw it again. Left out: `mount` is called again |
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
| `page` | Optional: where people can read about it. |

A reviewer reads the module and checks that it does what its description says and asks for no more than it needs. `cargo test -p rt-ext catalog` checks the file. Whether an extension contacts servers, costs money or changes chats is worked out from its permissions, so it is not a field.

A server reads the catalog from the `main` branch. `RT_EXTENSION_CATALOG` names another index file by its address, or turns the catalog off with `off`.

An address that people install from needs only `manifest.json` with the module next to it, on the same site.

## For developers of RustyTavern

| Part | Where |
|---|---|
| Manifest check | `crates/rt-ext/src/manifest.rs` |
| Installed extensions and grants | `crates/rt-store/src/extensions.rs`; `require` is the one check |
| Install, enable and frame routes | `crates/rt-server/src/ext_install.rs` |
| Catalog index, hashes, versions | `crates/rt-ext/src/catalog.rs` |
| Catalog, install by address and update check | `crates/rt-server/src/ext_catalog.rs`, `crates/rt-store/src/extension_sources.rs` |
| Chat and model calls of extensions | `crates/rt-server/src/ext_calls.rs` |
| SDK types and runtime | `sdk/ui/index.d.ts`, `sdk/ui/runtime.js` |
| Host in the web client | `web/src/lib/ext/` (`methods.ts` lists every call) |
| Message renderers | `web/src/lib/ext/rows.svelte.ts` (what is in view), `web/src/components/ext/MessageView.svelte` |
| Tests | `e2e/tests/extensions.spec.ts`, `extensions-sandbox.spec.ts`, `extension-catalog.spec.ts`, `message-renderer.spec.ts` (2,000 messages) |

To add a permission: `manifest.rs`, its text in `permissions.ts`, and `effects.ts`, which says whether it contacts servers, costs money or changes chats.

To add a call: a method in `methods.ts` with its permission and parameters, a route that calls `require` in the same transaction as its work, the runtime and the types, and a line in the hostile test.
