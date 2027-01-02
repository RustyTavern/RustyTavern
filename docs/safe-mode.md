# Safe mode and settings snapshots

If RustyTavern stops loading after you change a setting, add an extension or paste custom CSS, safe mode gets you back in so you can undo it. Your chats, characters and images are never touched by any of this.

## When it turns on

Every start is counted in `start-state.json` in the data folder. A start is good, and the count goes back to zero, when:

- a client finishes loading (it opens its event stream), or
- nobody opened the page and the server ran for a minute or stopped cleanly.

A start that is refused because another RustyTavern uses the data folder, or because the port is taken, is not counted.

After three starts in a row that never got that far, the next start is in safe mode. Once a client loads in safe mode the count is cleared, so the start after that is a normal one.

You can also ask for it:

```
rustytavern --safe-mode
```

or set `RUSTYTAVERN_SAFE_MODE=1` (Docker, services).

## What it does

In safe mode clients load without extensions and without custom CSS, and the server refuses calls from extensions in pages that were already open. Nothing is deleted or changed: the settings stay as they are until you change them or restore a snapshot.

An admin can turn safe mode off without a restart; pages loaded afterwards run extensions and custom CSS again.

Custom CSS that hides the page does not count as a failed start. Add `?css=off` to the address to open one page without it, then fix it in Settings, Appearance. `?extensions=off` does the same for extensions.

## Settings snapshots

A snapshot is a copy of all of one account's settings. One is taken:

- at each start, for every account whose settings changed since its last snapshot,
- when you ask for one,
- before every restore, holding the settings the restore replaces.

The newest 20 per account are kept.

Restoring a snapshot sets changed settings back and removes settings added since. Each change gets a new revision, so other tabs and devices update in place. Because the replaced settings are snapshotted first, a restore can itself be undone.

## API

| Request | Result |
| --- | --- |
| `GET /api/health` | includes `safe_mode` (no login needed) |
| `GET /api/safe-mode` | `{active, reason, failed_starts, limit}`; `reason` is `failed_starts`, `requested` or null |
| `POST /api/safe-mode/leave` | admin only; same shape as the status |
| `GET /api/settings/snapshots` | `{snapshots: [{id, label, created_at, keys}]}`, newest first; `label` is `start`, `manual` or `before_restore` |
| `POST /api/settings/snapshots {op_id}` | `{id}` |
| `POST /api/settings/snapshots/{id}/restore {op_id}` | `{kept, changed}`; `kept` is the snapshot of what was replaced |

Safe mode was inspired by TauriTavern's.
