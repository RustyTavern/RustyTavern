# Extensions

Extensions add panels, message buttons and slash commands to RustyTavern (EXT-01). This page is for the people who use them and the people who write them. How the isolation works is in [extension-sandbox.md](extension-sandbox.md).

## Using extensions

**Install (admin).** Settings, Extensions, "Install from a folder…". Pick the extension's folder, or its files where the browser cannot pick a folder. Picking a newer version updates it and keeps what it stored.

**Turn on (each user).** An installed extension runs for nobody until they turn it on. The switch shows what it asks for, and nothing runs before you agree. An update that needs more stays off for you until you agree again.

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

An extension is a folder with `manifest.json` and one ES module. `sdk/ui/examples/word-count/` uses most of the SDK in about 170 lines; copy it to start.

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

Permissions: `ui:panel`, `ui:message-action`, `ui:slash-command`, `storage`, `chat:read`, `chat:write`, `generate`. `rt.ui.toast` needs none.

The types in `sdk/ui/index.d.ts` describe every call. For completion in an editor, add `/** @type {import('<path>/sdk/ui').Activate} */` above the function.

### Rules worth knowing

- **It runs once per open tab.** Keep anything that matters in `rt.storage`, not in variables.
- **Panels are described, not drawn.** `render` takes the whole view each time; the app draws it in the user's theme. Give a control a `key` if things around it come and go. There is no HTML.
- **A write can conflict.** `rt.storage.set` rejects with the code `conflict` when another tab or device changed the value since it was read. Read it again and decide.
- **Model requests are jobs on the server.** They run behind chat replies and go on when the tab closes. Call `rt.model.list()` at the start to pick up results, and `rt.model.used(id)` when a result was dealt with. At most 4 can wait at a time.
- **Chats:** an extension works on chats that are on screen, or on the one used last while its panel covers it.
- **Limits:** 50 calls at once, then 100 per second; three toasts in five seconds; 2000 nodes in a panel. Storage limits are in [extension-storage.md](extension-storage.md). An extension that does not answer for 3 seconds is stopped, so split long work up.
- **Full access** extensions get the same `rt` and the page as well. The page's own code is not an API and changes without notice.

The SDK is 0.x: a minor version may break extensions until 1.0.

## For developers of RustyTavern

| Part | Where |
|---|---|
| Manifest check | `crates/rt-ext/src/manifest.rs` |
| Installed extensions and grants | `crates/rt-store/src/extensions.rs`; `require` is the one check |
| Install, enable and frame routes | `crates/rt-server/src/ext_install.rs` |
| Chat and model calls of extensions | `crates/rt-server/src/ext_calls.rs` |
| SDK types and runtime | `sdk/ui/index.d.ts`, `sdk/ui/runtime.js` |
| Host in the web client | `web/src/lib/ext/` (`methods.ts` lists every call) |
| Tests | `e2e/tests/extensions.spec.ts`, `extensions-sandbox.spec.ts` |

To add a call: a method in `methods.ts` with its permission and parameters, a route that calls `require` in the same transaction as its work, the runtime and the types, and a line in the hostile test.
